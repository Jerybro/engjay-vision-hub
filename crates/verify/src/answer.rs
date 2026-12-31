use model::Verdict;
use serde_json::Value;

use crate::{Error, Opinion};

/// 只收規定的格式。
pub fn read_answer(text: &str) -> Result<Opinion, Error> {
    let answer = brain::object(text)?;
    let verdict = match answer.get("answer").and_then(Value::as_str) {
        Some("yes") => Verdict::Supported,
        Some("no") => Verdict::Rejected,
        Some("unsure") => Verdict::Unsure,
        _ => return Err(brain::Error::BadAnswer("答案不是 yes、no、unsure".into()).into()),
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
