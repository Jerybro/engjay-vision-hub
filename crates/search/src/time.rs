//! 日期與時段的說法。

use std::sync::LazyLock;

use chrono::{Datelike, Days, Duration, Months, NaiveDate, NaiveTime};
use regex::{Captures, Regex};

use crate::Reader;
use crate::words::pattern;

const NUMBER: &str = r"(\d{1,4}|[零一二兩三四五六七八九十]{1,3}|半)";
const HOUR: &str = r"(\d{1,2}|[零一二兩三四五六七八九十]{1,3})\s*[點時](?:半|整|\d{1,2}分?)?";
const PARTS: [(&str, u32, u32); 10] = [
    ("凌晨", 0, 6),
    ("半夜", 0, 6),
    ("清晨", 5, 8),
    ("早上", 6, 12),
    ("上午", 6, 12),
    ("中午", 11, 14),
    ("下午", 12, 18),
    ("傍晚", 17, 19),
    ("晚上", 18, 24),
    ("夜間", 18, 6),
];

static RECENT: LazyLock<Regex> = LazyLock::new(|| {
    let span = format!(r"{NUMBER}\s*個?\s*(分鐘|小時|天|週|周|星期|月)");
    pattern(&format!(r"(?:最近|過去|近)\s*{span}(?:以內|內)?|{span}(?:以內|內)"))
});
static DATE: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?:(\d{4})\s*[年/-]\s*)?(\d{1,2})\s*([月/-])\s*(\d{1,2})\s*[日號]?"));
static DAY: LazyLock<Regex> =
    LazyLock::new(|| pattern("前天|昨天|昨晚|今天|今晚|上[週周]|上星期|[這本][週周]|這星期|上個?月|這個月|本月"));
static SPAN: LazyLock<Regex> = LazyLock::new(|| {
    let part = part_words();
    pattern(&format!(r"({part})?\s*{HOUR}\s*(?:到|至|~|-)\s*({part})?\s*{HOUR}"))
});
static SINGLE: LazyLock<Regex> = LazyLock::new(|| {
    let part = part_words();
    pattern(&format!(r"({part})?\s*{HOUR}\s*(以後|之後|以前|之前|後|前)?"))
});
static PART: LazyLock<Regex> = LazyLock::new(|| pattern(&part_words()));

fn part_words() -> String {
    PARTS.map(|(word, _, _)| word).join("|")
}

/// 「3」「十二」「二十三」。
fn number(text: &str) -> Option<u32> {
    if let Ok(plain) = text.parse() {
        return Some(plain);
    }
    let digit = |c| {
        "零一二三四五六七八九"
            .chars()
            .position(|d| d == c)
            .or((c == '兩').then_some(2))
            .map(|n| n as u32)
    };
    let all = |t: &str| t.chars().map(digit).try_fold(0, |sum, d| Some(sum * 10 + d?));
    match text.split_once('十') {
        Some((tens, ones)) => Some(if tens.is_empty() { 1 } else { all(tens)? } * 10 + all(ones)?),
        None => all(text),
    }
}

fn hour(part: &str, text: &str) -> Option<u32> {
    let hour = number(text)?;
    Some(match part {
        "晚上" | "夜間" if hour == 12 => 24,
        "半夜" | "凌晨" if hour == 12 => 0,
        "中午" if hour < 6 => hour + 12,
        "下午" | "傍晚" | "晚上" | "夜間" if hour < 12 => hour + 12,
        _ => hour,
    })
}

/// 前後不能緊接著數字或英文字母，免得把「B1/2」「12/250」當日期。
fn stands_alone(text: &str, found: &Captures<'_>) -> bool {
    let Some(whole) = found.get(0) else { return false };
    let before = text.get(..whole.start()).and_then(|t| t.chars().next_back());
    let after = text.get(whole.end()..).and_then(|t| t.chars().next());
    let clear = |c: Option<char>| !c.is_some_and(|c| c.is_ascii_alphanumeric());
    // 沒寫年份時「1-2」太容易是編號，只認「1月2日」「1/2」
    let dash_without_year = found.get(1).is_none() && found.get(3).is_some_and(|s| s.as_str() == "-");
    clear(before) && clear(after) && !dash_without_year
}

impl Reader {
    fn at(&self, day: NaiveDate, hour: u32) -> i64 {
        store::stamp(
            self.now.timezone(),
            day.and_time(NaiveTime::MIN) + Duration::hours(hour.into()),
        )
    }

    fn between(&mut self, start: i64, end: i64, said: &str) {
        self.filter.start = Some(start);
        self.filter.end = Some(end);
        let show = |at| chrono::DateTime::from_timestamp(at, 0).map(|t| t.with_timezone(&self.now.timezone()));
        let (from, to) = (show(start).unwrap_or(self.now), show(end).unwrap_or(self.now));
        self.day_note = Some(format!(
            "時間：{said}（{} 起，到 {} 前）",
            from.format("%m/%d %H:%M"),
            to.format("%m/%d %H:%M")
        ));
    }

    fn whole_days(&mut self, first: NaiveDate, next: NaiveDate, said: &str) {
        self.day = (next - first == Duration::days(1)).then_some(first);
        self.between(self.at(first, 0), self.at(next, 0), said);
    }

    fn not_used(&mut self, said: &str) {
        self.notes.push(format!("看不懂「{said}」，這個條件沒有套用"));
    }

    pub fn days(&mut self) {
        if let Some(found) = self.take(&RECENT) {
            return self.recent(&found);
        }
        if let Some(found) = self.take_if(&DATE, stands_alone) {
            return self.date(&found);
        }
        let Some(said) = self.take(&DAY).and_then(|f| f.into_iter().next()) else {
            return;
        };
        let today = self.now.date_naive();
        let monday = today - Days::new(today.weekday().num_days_from_monday().into());
        let month = today.with_day(1).unwrap_or(today);
        let (first, next) = match said.as_str() {
            "前天" => (today - Days::new(2), today - Days::new(1)),
            "昨天" | "昨晚" => (today - Days::new(1), today),
            "今天" | "今晚" => (today, today + Days::new(1)),
            "上週" | "上周" | "上星期" => (monday - Days::new(7), monday),
            "上個月" | "上月" => (month - Months::new(1), month),
            "這個月" | "本月" => (month, month + Months::new(1)),
            _ => (monday, monday + Days::new(7)),
        };
        self.whole_days(first, next, &said);
        if said.ends_with('晚') {
            self.rest.push_str(" 晚上");
        }
    }

    fn recent(&mut self, found: &[String]) {
        let [said, a, b, c, d] = found else { return };
        let (amount, unit) = if a.is_empty() { (c, d) } else { (a, b) };
        let seconds = match unit.as_str() {
            "分鐘" => 60,
            "小時" => 3600,
            "天" => 86_400,
            "月" => 30 * 86_400,
            _ => 7 * 86_400,
        };
        let length = if amount == "半" {
            Some(seconds / 2)
        } else {
            number(amount).map(|n| i64::from(n) * seconds)
        };
        match length {
            Some(length) if length > 0 => {
                let now = self.now.timestamp();
                self.between(now - length, now + 1, said);
            }
            _ => self.not_used(said),
        }
    }

    fn date(&mut self, found: &[String]) {
        let [said, year, month, _, day] = found else { return };
        let today = self.now.date_naive();
        let (Some(month), Some(date)) = (number(month), number(day)) else {
            return self.not_used(said);
        };
        let asked = number(year).filter(|_| !year.is_empty()).map(|y| y as i32);
        let first = match asked {
            Some(year) => NaiveDate::from_ymd_opt(year, month, date),
            // 沒寫年份：最近一次已經到了的那一天；2/29 可能要往回找幾年
            None => (0..8)
                .filter_map(|back| NaiveDate::from_ymd_opt(today.year() - back, month, date))
                .find(|day| *day <= today),
        };
        match first {
            Some(first) => self.whole_days(first, first + Days::new(1), &format!("{}", first.format("%Y/%m/%d"))),
            None => self.not_used(said),
        }
    }

    pub fn clock(&mut self) {
        if let Some(found) = self.take(&SPAN) {
            let [said, part, from, late_part, to] = found.as_slice() else {
                return;
            };
            let first = hour(part, from);
            let mut last = hour(if late_part.is_empty() { part } else { late_part }, to);
            if late_part.is_empty() && last <= first {
                last = hour("", to); // 「晚上 10 點到 2 點」的 2 點是隔天凌晨
            }
            self.hours(first.map(|h| h % 24), last, said);
        } else if let Some(found) = self.take(&SINGLE) {
            let [said, part, at, side] = found.as_slice() else {
                return;
            };
            let at = hour(part, at);
            match side.chars().last() {
                Some('後') => self.hours(at, Some(24), said),
                Some('前') => self.hours(Some(0), at, said),
                _ => self.hours(at.map(|h| h % 24), at.map(|h| h % 24 + 1), said),
            }
        } else if let Some(said) = self.take(&PART).and_then(|f| f.into_iter().next()) {
            let part = PARTS.iter().find(|(word, _, _)| *word == said);
            self.hours(part.map(|p| p.1), part.map(|p| p.2), &said);
        }
    }

    fn hours(&mut self, first: Option<u32>, last: Option<u32>, said: &str) {
        let (Some(first), Some(last)) = (first, last) else {
            return self.not_used(said);
        };
        if first == last || first > 23 || last > 24 {
            return self.not_used(said);
        }
        // 某一天的跨夜時段：從當天晚上到隔天早上，不是當天的凌晨加晚上
        if let (true, Some(day)) = (first > last, self.day) {
            return self.between(self.at(day, first), self.at(day + Days::new(1), last), said);
        }
        self.filter.hours = Some((first, last));
        let whole = if said.contains(['半', '分']) && !said.contains("半夜") {
            "，以整點計"
        } else {
            ""
        };
        self.notes.push(format!("時段：{first}:00 到 {last}:00{whole}"));
    }
}
