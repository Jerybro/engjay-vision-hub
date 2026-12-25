//! 一段時間的統計與匯出。每個比例都帶分母，沒有資料就沒有百分比，不寫 0%。

use std::collections::{BTreeMap, HashMap};
use std::io::{Cursor, ErrorKind, Write};
use std::path::Path;

use chrono::NaiveDate;
use model::{Event, Status, Verdict, kinds};
use serde::Serialize;
use store::{Filter, Store};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] store::Error),
    #[error("匯出失敗：{0}")]
    Csv(#[from] csv::Error),
    #[error("打包失敗：{0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("讀不到影像：{0}")]
    Io(#[from] std::io::Error),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Ratio {
    pub part: u32,
    pub whole: u32,
    /// 一位小數；分母是 0 就沒有
    pub percent: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct StatusCount {
    pub code: Status,
    pub name: &'static str,
    pub count: u32,
}

#[derive(Debug, Serialize)]
pub struct KindCount {
    pub name: String,
    pub count: u32,
    pub false_rate: Ratio,
}

#[derive(Debug, Serialize)]
pub struct DayCount {
    pub date: NaiveDate,
    pub count: u32,
}

#[derive(Debug, Serialize)]
pub struct ChannelCount {
    pub name: String,
    pub count: u32,
    pub hours: [u32; 24],
}

#[derive(Debug, Serialize)]
pub struct Summary {
    pub total: u32,
    pub statuses: Vec<StatusCount>,
    pub handled: Ratio,
    /// 誤報 ÷（屬實＋誤報）；未處理和不關注不算
    pub false_rate: Ratio,
    /// AI 複核和人的判斷相同 ÷ 兩邊都有明確答案的
    pub ai_agree: Ratio,
    /// 從收到到處理的中位數
    pub median_minutes: Option<f64>,
    pub kinds: Vec<KindCount>,
    pub days: Vec<DayCount>,
    pub channels: Vec<ChannelCount>,
}

fn ratio(part: u32, whole: u32) -> Ratio {
    let percent = (whole > 0).then(|| (f64::from(part) * 1000.0 / f64::from(whole)).round() / 10.0);
    Ratio { part, whole, percent }
}

fn median(mut values: Vec<i64>) -> Option<i64> {
    values.sort_unstable();
    let middle = values.len() / 2;
    let upper = *values.get(middle)?;
    if values.len() % 2 == 1 {
        Some(upper)
    } else {
        Some((values.get(middle - 1)? + upper) / 2)
    }
}

/// [first, last] 兩天都算在內；base 是其他條件，例如只看某些攝影機。沒有警報的日子也列出來，是 0。
pub fn summary(store: &Store, first: NaiveDate, last: NaiveDate, base: &Filter) -> Result<Summary, Error> {
    let mut statuses: HashMap<Status, u32> = HashMap::new();
    let mut by_kind: BTreeMap<String, (u32, u32, u32)> = BTreeMap::new(); // 總數、誤報、有判斷
    let mut by_day: BTreeMap<NaiveDate, u32> = first.iter_days().take_while(|d| *d <= last).map(|d| (d, 0)).collect();
    let mut by_channel: BTreeMap<String, [u32; 24]> = BTreeMap::new();
    let mut waits = Vec::new();
    let (mut agree, mut compared) = (0, 0);

    store.each_event(&days(store, first, last, base), None, None, |e| {
        let (day, hour) = store.day_hour(e.happened_at);
        *statuses.entry(e.status).or_default() += 1;
        *by_day.entry(day).or_default() += 1;
        if let Some(slot) = by_channel.entry(e.channel_name).or_default().get_mut(hour) {
            *slot += 1;
        }
        let judged = match e.status {
            Status::Confirmed => Some(true),
            Status::FalseAlarm => Some(false),
            Status::Open | Status::Ignored => None,
        };
        let kind = by_kind.entry(kinds::name(&e.kind).to_owned()).or_default();
        kind.0 += 1;
        kind.1 += u32::from(judged == Some(false));
        kind.2 += u32::from(judged.is_some());
        let seen = match e.verdict {
            Verdict::Supported => Some(true),
            Verdict::Rejected => Some(false),
            Verdict::None | Verdict::Unsure | Verdict::Failed => None,
        };
        if let (Some(human), Some(ai)) = (judged, seen) {
            compared += 1;
            agree += u32::from(human == ai);
        }
        waits.extend(e.handled_at.map(|at| at - e.received_at));
    })?;

    let count = |s: Status| statuses.get(&s).copied().unwrap_or_default();
    let total = statuses.values().sum();
    let mut kinds: Vec<KindCount> = by_kind
        .into_iter()
        .map(|(name, (count, wrong, judged))| KindCount {
            name,
            count,
            false_rate: ratio(wrong, judged),
        })
        .collect();
    kinds.sort_by_key(|k| std::cmp::Reverse(k.count));
    let mut channels: Vec<ChannelCount> = by_channel
        .into_iter()
        .map(|(name, hours)| ChannelCount {
            name,
            count: hours.iter().sum(),
            hours,
        })
        .collect();
    channels.sort_by_key(|c| std::cmp::Reverse(c.count));
    Ok(Summary {
        total,
        statuses: Status::ALL
            .iter()
            .map(|s| StatusCount {
                code: *s,
                name: s.label(),
                count: count(*s),
            })
            .collect(),
        handled: ratio(total - count(Status::Open), total),
        false_rate: ratio(
            count(Status::FalseAlarm),
            count(Status::FalseAlarm) + count(Status::Confirmed),
        ),
        ai_agree: ratio(agree, compared),
        median_minutes: median(waits).map(|s| (s as f64 / 6.0).round() / 10.0),
        kinds,
        days: by_day
            .into_iter()
            .map(|(date, count)| DayCount { date, count })
            .collect(),
        channels,
    })
}

fn days(store: &Store, first: NaiveDate, last: NaiveDate, base: &Filter) -> Filter {
    let next = last.succ_opt().unwrap_or(last);
    Filter {
        start: Some(store.midnight(first)),
        end: Some(store.midnight(next)),
        ..base.clone()
    }
}

/// 試算表會把這些開頭的格子當公式執行，前面加單引號擋掉。
fn cell(text: &str) -> String {
    if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{text}")
    } else {
        text.to_owned()
    }
}

type Table = csv::Writer<Vec<u8>>;

fn table() -> Result<Table, Error> {
    let mut out = csv::Writer::from_writer("\u{feff}".as_bytes().to_vec()); // 有這個開頭，Excel 才認得是 UTF-8
    out.write_record([
        "編號",
        "時間",
        "裝置",
        "攝影機",
        "類型",
        "狀態",
        "AI 複核",
        "AI 理由",
        "畫面描述",
    ])?;
    Ok(out)
}

fn line(out: &mut Table, store: &Store, e: &Event) -> csv::Result<()> {
    out.write_record([
        e.id.to_string(),
        store.local(e.happened_at).format("%Y-%m-%d %H:%M:%S").to_string(),
        cell(&e.device),
        cell(&e.channel_name),
        cell(kinds::name(&e.kind)),
        e.status.label().to_owned(),
        e.verdict.label().to_owned(),
        cell(&e.verdict_reason),
        cell(&e.caption),
    ])
}

fn finish(out: Table) -> Result<Vec<u8>, Error> {
    out.into_inner().map_err(|e| csv::Error::from(e.into_error()).into())
}

pub fn csv(store: &Store, first: NaiveDate, last: NaiveDate, base: &Filter) -> Result<Vec<u8>, Error> {
    let mut out = table()?;
    let mut broken = None;
    store.each_event(&days(store, first, last, base), None, None, |e: Event| {
        if let Err(error) = line(&mut out, store, &e) {
            broken.get_or_insert(error);
        }
    })?;
    broken.map_or_else(|| finish(out), |error| Err(error.into()))
}

/// 挑好的警報打包：一張表，加上每一筆的影像（檔名是警報編號）。
pub fn pack(store: &Store, events: &[Event]) -> Result<Vec<u8>, Error> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let stored = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut out = table()?;
    for e in events {
        line(&mut out, store, e)?;
        let Some(name) = &e.image else { continue };
        let kind = Path::new(name).extension().and_then(|x| x.to_str()).unwrap_or("jpg");
        match std::fs::read(store.image_file(name)) {
            Ok(image) => {
                zip.start_file(format!("{}.{kind}", e.id), stored)?;
                zip.write_all(&image)?;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {} // 影像已過期刪除，表裡仍留著這一筆
            Err(error) => return Err(error.into()),
        }
    }
    zip.start_file("警報.csv", stored)?;
    zip.write_all(&finish(out)?)?;
    Ok(zip.finish()?.into_inner())
}
