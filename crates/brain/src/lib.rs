//! 和語言／看圖模型說話。接任何相容 OpenAI 的服務（vLLM、llama.cpp、Ollama…）。

mod keys;

use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde_json::{Map, Value, json};

pub use keys::{answers, asks, passes};

const TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// 等一下再試就可能好
    #[error("模型服務暫時連不上：{0}")]
    Offline(String),
    #[error("模型服務拒絕這個請求（{0}）")]
    Refused(u16),
    #[error("模型沒有照格式回答：{0}")]
    BadAnswer(String),
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub url: String,
    /// 看圖兼對話的模型
    pub model: String,
    pub key: String,
    /// 把文字變成向量的模型；沒有就用字面搜尋
    pub embed_model: Option<String>,
}

pub struct Brain {
    settings: Settings,
    agent: ureq::Agent,
}

fn mime(image: &[u8]) -> &'static str {
    if image.starts_with(b"\x89PNG") {
        "image/png"
    } else {
        "image/jpeg"
    }
}

impl Brain {
    pub fn new(settings: Settings) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .build();
        Self {
            settings,
            agent: config.into(),
        }
    }

    pub fn model(&self) -> &str {
        &self.settings.model
    }

    fn call(&self, path: &str, body: &Value) -> Result<Value, Error> {
        let url = format!("{}/{path}", self.settings.url.trim_end_matches('/'));
        let mut request = self.agent.post(&url);
        if !self.settings.key.is_empty() {
            request = request.header("Authorization", format!("Bearer {}", self.settings.key));
        }
        let mut reply = request.send_json(body).map_err(|e| Error::Offline(e.to_string()))?;
        match reply.status().as_u16() {
            200 => {}
            code @ (408 | 429 | 500..=599) => return Err(Error::Offline(format!("狀態 {code}"))),
            code => return Err(Error::Refused(code)),
        }
        reply
            .body_mut()
            .read_json()
            .map_err(|e| Error::BadAnswer(format!("回傳的不是 JSON（{e}）")))
    }

    /// 問一次。影像放在文字前面。
    pub fn ask(&self, text: &str, images: &[&[u8]], most: u32) -> Result<String, Error> {
        let mut content: Vec<Value> = images
            .iter()
            .map(|i| json!({"type": "image_url", "image_url": {"url": format!("data:{};base64,{}", mime(i), BASE64_STANDARD.encode(i))}}))
            .collect();
        content.push(json!({"type": "text", "text": text}));
        let body = json!({"model": self.settings.model, "temperature": 0, "max_tokens": most,
            "messages": [{"role": "user", "content": content}]});
        let answer = self.call("chat/completions", &body)?;
        let text = answer.pointer("/choices/0/message/content").and_then(Value::as_str);
        let text = text.ok_or_else(|| Error::BadAnswer("回傳裡沒有文字".into()))?;
        // 思考過程不是答案
        Ok(text
            .rsplit_once("</think>")
            .map_or(text, |(_, after)| after)
            .trim()
            .to_owned())
    }

    pub fn can_embed(&self) -> bool {
        self.settings.embed_model.is_some()
    }

    /// 文字變成向量；沒設定就是 None。
    pub fn embed(&self, text: &str) -> Result<Option<Vec<f32>>, Error> {
        let Some(model) = &self.settings.embed_model else {
            return Ok(None);
        };
        let answer = self.call("embeddings", &json!({"model": model, "input": text}))?;
        let numbers = answer.pointer("/data/0/embedding").and_then(Value::as_array);
        let vector: Option<Vec<f32>> = numbers.and_then(|n| n.iter().map(|v| v.as_f64().map(|v| v as f32)).collect());
        match vector {
            Some(v) if !v.is_empty() => Ok(Some(v)),
            _ => Err(Error::BadAnswer("回傳裡沒有向量".into())),
        }
    }
}

/// 只收一個 JSON 物件。程式碼框可以剝掉，前後多了別的字就算沒照格式。
pub fn object(text: &str) -> Result<Map<String, Value>, Error> {
    let body = text.trim();
    let body = body
        .strip_prefix("```")
        .and_then(|b| b.strip_suffix("```"))
        .map_or(body, |b| b.trim_start_matches("json"));
    match serde_json::from_str(body.trim()) {
        Ok(Value::Object(object)) => Ok(object),
        _ => Err(Error::BadAnswer("不是 JSON 物件".into())),
    }
}
