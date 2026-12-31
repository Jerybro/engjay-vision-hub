//! 看圖步驟的固定欄位：問的時候列出要什麼，收的時候型別不對就不算。

use model::{AnswerKey, Compare, KeyKind, Step, Test};
use serde_json::{Map, Value};

use crate::{Error, object};

/// 組出一個看圖步驟的完整問題。
pub fn asks(step: &Step, place: &str) -> String {
    let fields: Vec<String> = step
        .keys
        .iter()
        .map(|k| {
            let kind = match &k.kind {
                KeyKind::YesNo => "true 或 false".to_owned(),
                KeyKind::Number => "數字".to_owned(),
                KeyKind::Text => "繁體中文文字".to_owned(),
                KeyKind::Choice { options } => format!("只能是其中之一：{}", options.join("、")),
            };
            format!("- \"{}\"：{kind}", k.name)
        })
        .collect();
    format!(
        "這是監視器在「{place}」拍到的畫面。\n{}\n只看畫面裡真的看得到的東西；某個欄位看不出來就填 null，不要猜。\n\
         只輸出一個 JSON 物件，不要有其他文字，欄位如下：\n{}\n- \"說明\"：一句話描述畫面，繁體中文",
        step.question.trim(),
        fields.join("\n")
    )
}

fn fits(kind: &KeyKind, value: &Value) -> bool {
    match kind {
        KeyKind::YesNo => value.is_boolean(),
        KeyKind::Number => value.is_number(),
        KeyKind::Text => value.is_string(),
        KeyKind::Choice { options } => value.as_str().is_some_and(|v| options.iter().any(|o| o == v)),
    }
}

/// 收回答。缺的和 null 當作看不出來；型別不對就整份不算。
pub fn answers(keys: &[AnswerKey], text: &str) -> Result<Map<String, Value>, Error> {
    let got = object(text)?;
    let mut kept = Map::new();
    for key in keys {
        match got.get(&key.name) {
            None | Some(Value::Null) => {}
            Some(value) if fits(&key.kind, value) => {
                kept.insert(key.name.clone(), value.clone());
            }
            Some(_) => return Err(Error::BadAnswer(format!("「{}」的內容不對", key.name))),
        }
    }
    if let Some(note) = got.get("說明").and_then(Value::as_str) {
        kept.insert("說明".into(), note.chars().take(500).collect::<String>().into());
    }
    Ok(kept)
}

/// 看不出來的欄位一律不成立。
pub fn passes(test: &Test, answers: &Map<String, Value>) -> bool {
    match test {
        Test::Always => true,
        Test::Is { key, yes } => answers.get(key).and_then(Value::as_bool) == Some(*yes),
        Test::Number { key, compare, value } => {
            answers.get(key).and_then(Value::as_f64).is_some_and(|n| match compare {
                Compare::AtLeast => n >= *value,
                Compare::AtMost => n <= *value,
            })
        }
        Test::Equals { key, text } => answers.get(key).and_then(Value::as_str) == Some(text),
    }
}

#[cfg(test)]
mod tests {
    use model::{AnswerKey, Compare, KeyKind, Test};

    use super::{answers, passes};

    #[test]
    fn unknown_never_passes_and_wrong_types_are_refused() {
        let keys = [
            AnswerKey {
                name: "有火".into(),
                kind: KeyKind::YesNo,
            },
            AnswerKey {
                name: "人數".into(),
                kind: KeyKind::Number,
            },
            AnswerKey {
                name: "程度".into(),
                kind: KeyKind::Choice {
                    options: vec!["輕".into(), "重".into()],
                },
            },
        ];
        let got = answers(&keys, r#"{"有火": null, "人數": 3, "說明": "三個人"}"#).unwrap();
        let fire = |yes| Test::Is {
            key: "有火".into(),
            yes,
        };
        assert!(!passes(&fire(true), &got) && !passes(&fire(false), &got));
        assert!(passes(
            &Test::Number {
                key: "人數".into(),
                compare: Compare::AtLeast,
                value: 3.0
            },
            &got
        ));
        assert!(!passes(
            &Test::Number {
                key: "人數".into(),
                compare: Compare::AtMost,
                value: 2.0
            },
            &got
        ));
        for wrong in [r#"{"有火": "是"}"#, r#"{"人數": "三"}"#, r#"{"程度": "中"}"#, "有火"] {
            assert!(answers(&keys, wrong).is_err(), "{wrong}");
        }
    }
}
