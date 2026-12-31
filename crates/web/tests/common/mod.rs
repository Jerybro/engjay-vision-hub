//! 測試共用：開一個放在暫存資料夾的平台，直接送請求給它。
#![allow(dead_code, reason = "每個測試檔只用到一部分")]

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value, json};
use store::Store;
use tower::ServiceExt;
use web::{App, Settings, router};

pub struct Hub {
    pub folder: tempfile::TempDir,
    pub hub: Arc<App>,
    pub app: Router,
    pub token: String,
}

pub fn hub(password: &str) -> Hub {
    let folder = tempfile::tempdir().unwrap();
    let env = HashMap::from([("HUB_PASSWORD", password.to_owned())]);
    let settings = Settings::read(|k| env.get(k).cloned())
        .unwrap()
        .with_data(folder.path().into());
    let store = Store::open(settings.data(), settings.zone()).unwrap();
    let token = store.add_device("一號機", 0).unwrap();
    let hub = App::new(settings, store).unwrap();
    Hub {
        folder,
        app: router(Arc::clone(&hub)),
        hub,
        token,
    }
}

/// 某個人用的；token 是 cookie 內容。
pub struct As<'a>(pub &'a Hub, pub String);

impl Hub {
    pub async fn call(
        &self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Body,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut request = Request::builder().method(method).uri(path);
        if !headers.iter().any(|(k, _)| *k == "host") {
            request = request.header("host", "localhost:8720");
        }
        for (key, value) in headers {
            request = request.header(*key, *value);
        }
        let reply = self.app.clone().oneshot(request.body(body).unwrap()).await.unwrap();
        let (head, body) = reply.into_parts();
        (
            head.status,
            head.headers,
            to_bytes(body, usize::MAX).await.unwrap().to_vec(),
        )
    }

    pub async fn json(&self, method: &str, path: &str, cookie: &str, body: Value) -> (StatusCode, Value) {
        let headers = [("content-type", "application/json"), ("cookie", cookie)];
        let body = if body.is_null() {
            Body::empty()
        } else {
            Body::from(body.to_string())
        };
        let (status, _, body) = self.call(method, path, &headers, body).await;
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    pub async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.json("GET", path, "", Value::Null).await
    }

    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.json("POST", path, "", body).await
    }

    pub async fn login(&self, name: &str, password: &str) -> As<'_> {
        let body = Body::from(json!({"name": name, "password": password}).to_string());
        let (status, head, _) = self
            .call("POST", "/login", &[("content-type", "application/json")], body)
            .await;
        assert_eq!(status, StatusCode::OK, "{name} 登入");
        As(
            self,
            head["set-cookie"]
                .to_str()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .to_owned(),
        )
    }

    pub async fn alarm(&self, id: usize) -> (StatusCode, Value) {
        self.alarm_at(id, 1).await
    }

    pub async fn alarm_at(&self, id: usize, channel: usize) -> (StatusCode, Value) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let body = json!({"alarm_id": id, "algo_model": "FireDetection", "channel_id": channel, "channel_name": format!("鍋爐區{channel}"),
            "capture_time": now, "BigImageData": "/9j/4AAQSkZJRg=="});
        self.post(&format!("/ingest/{}", self.token), body).await
    }
}

impl As<'_> {
    pub async fn get(&self, path: &str) -> (StatusCode, Value) {
        self.0.json("GET", path, &self.1, Value::Null).await
    }
    pub async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.0.json("POST", path, &self.1, body).await
    }
    pub async fn put(&self, path: &str, body: Value) -> (StatusCode, Value) {
        self.0.json("PUT", path, &self.1, body).await
    }
    pub async fn delete(&self, path: &str) -> (StatusCode, Value) {
        self.0.json("DELETE", path, &self.1, Value::Null).await
    }
    /// 新增並回傳編號。
    pub async fn add(&self, kind: &str, body: Value) -> i64 {
        let (status, reply) = self.post(&format!("/api/docs/{kind}"), body).await;
        assert_eq!(status, StatusCode::OK, "{kind} {reply}");
        reply["id"].as_i64().unwrap()
    }
}

pub fn camera(name: &str, site: i64) -> Value {
    json!({"name": name, "site": site, "active": true})
}

pub fn task(camera: i64) -> Value {
    json!({"name": format!("任務{camera}"), "camera": camera, "active": false, "kind": "進入區域", "severity": "medium", "cooldown": 60,
        "entry": {"type": "objects", "labels": ["person"], "confidence": 0.4, "check": {"type": "count", "compare": "at_least", "count": 1}}})
}
