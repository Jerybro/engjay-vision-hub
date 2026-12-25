use model::Verdict;
use serde_json::Value;

use crate::{Error, Opinion};

/// 只收規定的格式。思考過程和程式碼框可以剝掉，其他一律算沒照格式。
pub fn read_answer(text: &str) -> Result<Opinion, Error> {
    let body = text.rsplit_once("</think>").map_or(text, |(_, after)| after).trim();
    let body = body
        .strip_prefix("```")
        .and_then(|b| b.strip_suffix("```"))
        .map_or(body, |b| b.trim_start_matches("json"));
    let Ok(Value::Object(answer)) = serde_json::from_str(body.trim()) else {
        return Err(Error::BadAnswer("不是 JSON 物件"));
    };
    let verdict = match answer.get("answer").and_then(Value::as_str) {
        Some("yes") => Verdict::Supported,
        Some("no") => Verdict::Rejected,
        Some("unsure") => Verdict::Unsure,
        _ => return Err(Error::BadAnswer("答案不是 yes、no、unsure")),
    };
    let text = |key: &str| {
        answer
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .take(500)
            .collect()
    };
    Ok(Opinion {
        verdict,
        reason: text("reason"),
        caption: text("caption"),
    })
}
