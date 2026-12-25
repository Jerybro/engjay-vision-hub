//! 讀單一欄位。缺就說缺，矛盾就說矛盾。

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use chrono::{DateTime, NaiveDateTime};
use chrono_tz::Tz;
use model::{Area, Reading};
use serde_json::{Map, Value};

const MAX_IMAGE: usize = 8 * 1024 * 1024;
const MAX_TEXT: usize = 200;
const DAY: i64 = 86_400;
const YEAR_2020: i64 = 1_577_836_800;
const LOCAL_TIMES: [&str; 4] = [
    "%Y-%m-%d %H:%M:%S%.f",
    "%Y-%m-%dT%H:%M:%S%.f",
    "%Y/%m/%d %H:%M:%S",
    "%Y-%m-%d %H:%M",
];
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

fn head(text: &str) -> String {
    text.chars().take(40).collect()
}

/// 同一件事可能用好幾個欄位名。都沒有是「缺」，值不一樣是「有疑問」。
pub fn pick(payload: &Map<String, Value>, keys: &[&str]) -> Reading<String> {
    let mut found: Vec<(&str, String)> = Vec::new();
    for key in keys {
        let value = match payload.get(*key) {
            None | Some(Value::Null) => continue,
            Some(Value::String(text)) if text.trim().is_empty() => continue,
            Some(Value::String(text)) => text.trim().to_owned(),
            Some(Value::Number(number)) => number.to_string(),
            Some(Value::Bool(_) | Value::Array(_) | Value::Object(_)) => {
                return Reading::Doubt {
                    source: (*key).into(),
                    reason: format!("{key} 不是文字或數字"),
                };
            }
        };
        if value.chars().count() > MAX_TEXT {
            return Reading::Doubt {
                source: (*key).into(),
                reason: format!("{key} 太長（超過 {MAX_TEXT} 字）"),
            };
        }
        found.push((key, value));
    }
    let Some((key, value)) = found.first().cloned() else {
        return Reading::Missing {
            reason: format!("沒有欄位 {}", keys.join("／")),
        };
    };
    if found.iter().any(|(_, other)| *other != value) {
        let all: Vec<String> = found.iter().map(|(k, v)| format!("{k}={}", head(v))).collect();
        return Reading::Doubt {
            source: key.into(),
            reason: format!("欄位互相矛盾：{}", all.join("、")),
        };
    }
    Reading::Sure {
        value,
        source: key.into(),
    }
}

/// 秒、毫秒，或「2026-12-25 09:30:00」。沒寫時區的當作現場時區。
pub fn time(got: Reading<String>, now: i64, zone: Tz) -> Reading<i64> {
    let (text, source) = match got {
        Reading::Sure { value, source } => (value, source),
        Reading::Missing { reason } => return Reading::Missing { reason },
        Reading::Doubt { source, reason } => return Reading::Doubt { source, reason },
    };
    let Some(at) = moment(&text, zone) else {
        return Reading::Doubt {
            source,
            reason: format!("看不懂時間 {}", head(&text)),
        };
    };
    if !(YEAR_2020..=now + DAY).contains(&at) {
        let reason = format!("時間 {} 不合理（早於 2020 年或在未來），請檢查裝置時鐘", head(&text));
        return Reading::Doubt { source, reason };
    }
    Reading::Sure { value: at, source }
}

fn moment(text: &str, zone: Tz) -> Option<i64> {
    let whole = text
        .split_once('.')
        .map_or(text, |(w, rest)| if digits(rest) { w } else { text });
    if digits(whole) {
        let number: i64 = whole.parse().ok()?;
        return Some(if number >= 100_000_000_000 {
            number / 1000
        } else {
            number
        });
    }
    if let Ok(at) = DateTime::parse_from_rfc3339(text) {
        return Some(at.timestamp());
    }
    LOCAL_TIMES
        .iter()
        .find_map(|f| NaiveDateTime::parse_from_str(text, f).ok())
        .map(|at| store::stamp(zone, at))
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// 影像內容，或沒有影像的原因。影像壞掉不影響警報本身。
pub fn image(payload: &Map<String, Value>) -> Result<Vec<u8>, String> {
    let text = |key: &&str| payload.get(*key).and_then(Value::as_str).filter(|t| !t.is_empty());
    let Some(raw) = ["BigImageData", "image_data", "image"].iter().find_map(text) else {
        let linked = ["big_picture_url", "small_picture_url"].iter().find_map(text).is_some();
        return Err(if linked {
            "裝置只給影像連結，沒有給影像內容"
        } else {
            "裝置沒有送影像"
        }
        .into());
    };
    let body = if raw.starts_with("data:") {
        raw.split_once(',').map_or("", |(_, b)| b)
    } else {
        raw
    };
    if body.len() > MAX_IMAGE / 3 * 4 + 1024 {
        return Err("影像超過 8 MB，沒有保存".into());
    }
    let packed: Vec<u8> = body.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let Ok(data) = BASE64.decode(packed) else {
        return Err("影像內容不是有效的 base64".into());
    };
    if data.starts_with(b"\xff\xd8\xff") || data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok(data)
    } else {
        Err("影像不是 JPEG 或 PNG".into())
    }
}

/// 只收 0–1 比例的框；其他座標系不知道原圖大小，不換算。
pub fn areas(raw: Option<&Value>) -> Vec<Area> {
    let items = raw.and_then(Value::as_array).map_or(&[][..], Vec::as_slice);
    items
        .iter()
        .filter_map(|item| {
            let side = |key: &str| item.get(key)?.as_f64().filter(|n| (0.0..=1.0).contains(n));
            Some(Area {
                x: side("x")?,
                y: side("y")?,
                w: side("w")?,
                h: side("h")?,
            })
        })
        .take(50)
        .collect()
}

/// 待確認只留看得懂格式的份量，長字串（影像）換成長度。
pub fn shorten(value: &Value, depth: usize) -> Value {
    match value {
        Value::String(text) if text.chars().count() > MAX_TEXT => {
            Value::from(format!("{}…（共 {} 字）", head(text), text.chars().count()))
        }
        Value::Object(_) | Value::Array(_) if depth > 6 => Value::from("…"),
        Value::Object(fields) => {
            let short = |(k, v): (&String, &Value)| (k.chars().take(80).collect(), shorten(v, depth + 1));
            Value::Object(fields.iter().take(60).map(short).collect())
        }
        Value::Array(items) => {
            let mut short: Vec<Value> = items.iter().take(5).map(|v| shorten(v, depth + 1)).collect();
            if items.len() > 5 {
                short.push(Value::from(format!("…（共 {} 項）", items.len())));
            }
            Value::Array(short)
        }
        other => other.clone(),
    }
}
