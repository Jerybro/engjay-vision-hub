//! 接任何相容 OpenAI chat/completions 的服務（vLLM、llama.cpp、Ollama…）。

use std::path::Path;
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use model::kinds;
use serde_json::{Value, json};

use crate::{Error, Judge, Opinion, read_answer};

const TIMEOUT: Duration = Duration::from_secs(120);

pub struct Vlm {
    url: String,
    model: String,
    key: String,
    agent: ureq::Agent,
}

impl Vlm {
    pub fn new(url: &str, model: &str, key: &str) -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            .http_status_as_error(false)
            .build();
        let url = format!("{}/chat/completions", url.trim_end_matches('/'));
        Self {
            url,
            model: model.into(),
            key: key.into(),
            agent: config.into(),
        }
    }
}

fn prompt(kind: &str, channel: &str) -> String {
    format!(
        "這是監視器在「{channel}」拍到的畫面，系統發出「{}」警報。\n請確認：{}？\n\
         只看畫面裡真的看得到的東西，看不清楚就回答 unsure，不要猜。\n只輸出一個 JSON 物件，不要有其他文字：\n\
         {{\"answer\": \"yes 或 no 或 unsure\", \"reason\": \"一句話理由\", \"caption\": \"一句話描述畫面裡的人、物、動作\"}}\n\
         reason 和 caption 用繁體中文。",
        kinds::name(kind),
        kinds::question(kind)
    )
}

impl Judge for Vlm {
    fn model(&self) -> &str {
        &self.model
    }

    fn ask(&self, image: &Path, kind: &str, channel: &str) -> Result<Opinion, Error> {
        let mime = if image.extension().is_some_and(|x| x == "png") {
            "image/png"
        } else {
            "image/jpeg"
        };
        let picture = format!("data:{mime};base64,{}", BASE64_STANDARD.encode(std::fs::read(image)?));
        let body = json!({"model": self.model, "temperature": 0, "max_tokens": 1000, "messages": [{"role": "user", "content": [
            {"type": "image_url", "image_url": {"url": picture}}, {"type": "text", "text": prompt(kind, channel)}]}]});
        let mut request = self.agent.post(&self.url);
        if !self.key.is_empty() {
            request = request.header("Authorization", format!("Bearer {}", self.key));
        }
        let mut reply = request.send_json(&body).map_err(|e| Error::Offline(e.to_string()))?;
        match reply.status().as_u16() {
            200 => {}
            code @ (408 | 429 | 500..=599) => return Err(Error::Offline(format!("狀態 {code}"))),
            code => return Err(Error::Refused(code)),
        }
        let Ok(answer) = reply.body_mut().read_json::<Value>() else {
            return Err(Error::BadAnswer("回傳的不是 JSON"));
        };
        let text = answer.pointer("/choices/0/message/content").and_then(Value::as_str);
        read_answer(text.ok_or(Error::BadAnswer("回傳裡沒有文字"))?)
    }
}
