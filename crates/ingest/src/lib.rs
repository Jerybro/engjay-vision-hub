//! 收一次裝置的上報：讀懂就存成警報，讀不懂就說明原因、放進待確認，不猜。
//!
//! 加一種新格式：寫一個讀取函式，加進 `READERS`。回 `None` 代表不是這種格式。

mod fields;

use chrono_tz::Tz;
use model::{Draft, Reading};
use serde::Serialize;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use store::Store;

use fields::{areas, image, pick, time};

type Payload = Map<String, Value>;
type Outcome = Result<Draft, Vec<String>>;
type Reader = fn(&Payload, i64, Tz) -> Option<Outcome>;

const READERS: &[Reader] = &[edge_alarm, plain];

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Receipt {
    pub saved: Vec<i64>,
    pub repeated: Vec<i64>,
    pub pending: usize,
}

/// 一次可以是一筆，也可以是一串。每一筆各自算，壞的不拖累好的。
pub fn receive(store: &Store, device: i64, body: &[u8], now: i64) -> store::Result<Receipt> {
    let mut receipt = Receipt::default();
    let items = match serde_json::from_slice(body) {
        Ok(Value::Array(items)) => items,
        Ok(one) => vec![one],
        Err(error) => {
            let head = String::from_utf8_lossy(body.get(..200).unwrap_or(body));
            store.save_pending(device, &[format!("內容不是有效的 JSON（{error}）")], &head, now)?;
            receipt.pending = 1;
            return Ok(receipt);
        }
    };
    for item in items {
        match read(&item, now, store.zone()) {
            Ok(draft) => {
                let (id, new) = store.save_event(device, &draft, now)?;
                if new {
                    receipt.saved.push(id)
                } else {
                    receipt.repeated.push(id)
                }
            }
            Err(reasons) => {
                let raw = serde_json::to_string_pretty(&fields::shorten(&item, 0))?;
                store.save_pending(device, &reasons, &raw, now)?;
                receipt.pending += 1;
            }
        }
    }
    Ok(receipt)
}

pub fn read(item: &Value, now: i64, zone: Tz) -> Outcome {
    let Value::Object(payload) = item else {
        return Err(vec!["內容不是 JSON 物件".into()]);
    };
    READERS
        .iter()
        .find_map(|reader| reader(payload, now, zone))
        .unwrap_or_else(|| {
            let names: Vec<String> = payload.keys().take(30).map(|k| k.chars().take(40).collect()).collect();
            let shown = if names.is_empty() {
                "（空的）".into()
            } else {
                names.join("、")
            };
            Err(vec![format!("認不出格式；收到的欄位：{shown}")])
        })
}

/// 邊緣裝置的警報。欄位名稱對照裝置警報頁讀取的欄位；實際上報的格式還沒有用真機核對過。
fn edge_alarm(payload: &Payload, now: i64, zone: Tz) -> Option<Outcome> {
    let kind = pick(payload, &["algo_model", "alarm_type"]);
    (!matches!(kind, Reading::Missing { .. }))
        .then(|| build(payload, kind, pick(payload, &["capture_time", "alarm_time"]), now, zone))
}

/// 自己寫程式接進來時用：kind、channel_id、time 必填，見 README。
fn plain(payload: &Payload, now: i64, zone: Tz) -> Option<Outcome> {
    let kind = pick(payload, &["kind"]);
    (!matches!(kind, Reading::Missing { .. })).then(|| build(payload, kind, pick(payload, &["time"]), now, zone))
}

fn build(payload: &Payload, kind: Reading<String>, at: Reading<String>, now: i64, zone: Tz) -> Outcome {
    let mut reasons = Vec::new();
    let kind = required(kind, &mut reasons);
    let channel = required(pick(payload, &["channel_id"]), &mut reasons);
    let at = required(time(at, now, zone), &mut reasons);
    let own_id = optional(pick(payload, &["alarm_id"]), &mut reasons);
    let name = optional(pick(payload, &["channel_name"]), &mut reasons);
    let (Some(kind), Some(channel_id), Some(happened_at), true) = (kind, channel, at, reasons.is_empty()) else {
        return Err(reasons);
    };
    Ok(Draft {
        // 沒有編號就用內容算，裝置重送時才認得出是同一筆
        source_id: own_id.unwrap_or_else(|| {
            let text = Value::Object(payload.clone()).to_string();
            format!("sha256:{:x}", Sha256::digest(text.as_bytes()))
        }),
        severity: model::kinds::severity(&kind),
        task: None,
        detail: String::new(),
        kind,
        channel_name: name.unwrap_or_else(|| format!("通道 {channel_id}")),
        channel_id,
        happened_at,
        image: image(payload),
        areas: areas(payload.get("boxes")),
    })
}

fn required<T>(got: Reading<T>, reasons: &mut Vec<String>) -> Option<T> {
    match got {
        Reading::Sure { value, .. } => Some(value),
        Reading::Missing { reason } | Reading::Doubt { reason, .. } => {
            reasons.push(reason);
            None
        }
    }
}

/// 可以沒有，但不可以有疑問。
fn optional<T>(got: Reading<T>, reasons: &mut Vec<String>) -> Option<T> {
    if matches!(got, Reading::Missing { .. }) {
        None
    } else {
        required(got, reasons)
    }
}
