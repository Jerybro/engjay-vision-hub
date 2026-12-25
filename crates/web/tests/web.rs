#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use std::collections::HashMap;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{HeaderMap, Request, StatusCode};
use serde_json::{Value, json};
use store::Store;
use tower::ServiceExt;
use web::{App, Settings, SettingsError, router};

struct Hub {
    _folder: tempfile::TempDir,
    app: Router,
    token: String,
}

fn hub(password: &str) -> Hub {
    let folder = tempfile::tempdir().unwrap();
    let env = HashMap::from([("HUB_PASSWORD", password.to_owned())]);
    let settings = Settings::read(|k| env.get(k).cloned())
        .unwrap()
        .with_data(folder.path().into());
    let store = Store::open(settings.data(), settings.zone()).unwrap();
    let token = store.add_device("一號機", 0).unwrap();
    Hub {
        _folder: folder,
        app: router(App::new(settings, store).unwrap()),
        token,
    }
}

impl Hub {
    async fn call(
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
        let reply = Arc::new(self.app.clone())
            .as_ref()
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let (head, body) = reply.into_parts();
        (
            head.status,
            head.headers,
            to_bytes(body, usize::MAX).await.unwrap().to_vec(),
        )
    }

    async fn get(&self, path: &str) -> (StatusCode, Value) {
        let (status, _, body) = self.call("GET", path, &[], Body::empty()).await;
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    async fn post(&self, path: &str, body: Value) -> (StatusCode, Value) {
        let json = [("content-type", "application/json")];
        let (status, _, body) = self.call("POST", path, &json, Body::from(body.to_string())).await;
        (status, serde_json::from_slice(&body).unwrap_or_default())
    }

    async fn alarm(&self, id: usize) -> (StatusCode, Value) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let body = json!({"alarm_id": id, "algo_model": "FireDetection", "channel_id": 1, "channel_name": "鍋爐區",
            "capture_time": now, "BigImageData": "/9j/4AAQSkZJRg=="});
        self.post(&format!("/ingest/{}", self.token), body).await
    }
}

#[tokio::test]
async fn from_device_to_handled() {
    let hub = hub("");
    assert_eq!(
        hub.alarm(1).await,
        (
            StatusCode::OK,
            json!({"code": 0, "saved": [1], "repeated": [], "pending": 0})
        )
    );
    let (_, found) = hub.get("/api/events?q=%E4%BB%8A%E5%A4%A9%E5%A4%B1%E7%81%AB").await; // 今天失火
    assert_eq!(
        (&found["total"], &found["items"][0]["kind_name"]),
        (&json!(1), &json!("明火"))
    );
    let (status, head, _) = hub.call("GET", "/api/events/1/image", &[], Body::empty()).await;
    assert_eq!(
        (status, head["content-type"].to_str().unwrap()),
        (StatusCode::OK, "image/jpeg")
    );
    let judged = json!({"expected": "open", "status": "false_alarm", "who": "甲"});
    assert_eq!(
        hub.post("/api/events/1/handle", judged.clone()).await.1["status_name"],
        "誤報"
    );
    assert_eq!(hub.post("/api/events/1/handle", judged).await.1["code"], "changed");
    assert_eq!(hub.get("/api/events?status=false_alarm").await.1["total"], 1);
}

#[tokio::test]
async fn paging_walks_every_alarm_once() {
    let hub = hub("");
    for id in 0..120 {
        hub.alarm(id).await;
    }
    let (mut seen, mut path) = (Vec::new(), "/api/events".to_owned());
    loop {
        let (_, page) = hub.get(&path).await;
        seen.extend(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["id"].as_i64().unwrap()),
        );
        let Some(next) = page["next"].as_str() else { break };
        path = format!("/api/events?before={next}");
    }
    seen.sort_unstable();
    assert_eq!(seen, (1..=120).collect::<Vec<_>>());
}

#[tokio::test]
async fn bad_input_is_refused_with_a_reason() {
    let hub = hub("");
    hub.alarm(1).await;
    for path in [
        "/api/events?status=x",
        "/api/events?before=1",
        "/api/report?first=2026-12-25&last=2026-12-01",
        "/api/report?first=2020-01-01&last=2026-01-01",
        "/api/report?first=abc&last=2026-01-01",
    ] {
        let (status, body) = hub.get(path).await;
        assert_eq!(
            (status, &body["code"]),
            (StatusCode::BAD_REQUEST, &json!("bad_input")),
            "{path}"
        );
    }
    let nameless = json!({"expected": "open", "status": "ignored", "who": "  "});
    assert_eq!(
        hub.post("/api/events/1/handle", nameless).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(hub.get("/api/events/99").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn devices_need_the_right_token_and_a_sane_size() {
    let hub = hub("password1");
    assert_eq!(hub.post("/ingest/wrong", json!({})).await.0, StatusCode::NOT_FOUND);
    assert_eq!(hub.get("/ingest/wrong").await.0, StatusCode::NOT_FOUND);
    assert_eq!(hub.get(&format!("/ingest/{}", hub.token)).await.0, StatusCode::OK);
    assert_eq!(hub.alarm(1).await.0, StatusCode::OK, "上報不需要登入");
    let huge = Body::from(vec![b' '; 25 * 1024 * 1024]);
    let path = format!("/ingest/{}", hub.token);
    assert_eq!(
        hub.call("POST", &path, &[], huge).await.0,
        StatusCode::PAYLOAD_TOO_LARGE
    );
}

#[tokio::test]
async fn nothing_is_readable_without_login() {
    let hub = hub("password1");
    for path in [
        "/api/events",
        "/api/events/1",
        "/api/events/1/image",
        "/api/report?first=2026-12-01&last=2026-12-02",
        "/api/report.csv?first=2026-12-01&last=2026-12-02",
        "/api/system",
    ] {
        assert_eq!(hub.get(path).await.0, StatusCode::UNAUTHORIZED, "{path}");
    }
    assert_eq!(hub.call("GET", "/", &[], Body::empty()).await.1["location"], "/login");
    for forged in [
        "hub_session=9999999999.00",
        "hub_session=9999999999.",
        "hub_session=x",
        "hub_session=9999999999.zz",
    ] {
        assert_eq!(
            hub.call("GET", "/api/system", &[("cookie", forged)], Body::empty())
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
    }
    let json = [("content-type", "application/json")];
    let (_, head, _) = hub
        .call("POST", "/login", &json, Body::from(r#"{"password":"password1"}"#))
        .await;
    let cookie = head["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    let cookie = cookie.split(';').next().unwrap();
    assert_eq!(
        hub.call("GET", "/api/system", &[("cookie", cookie)], Body::empty())
            .await
            .0,
        StatusCode::OK
    );
}

#[tokio::test]
async fn guessing_passwords_is_slowed_down() {
    let hub = hub("password1");
    for _ in 0..10 {
        assert_eq!(
            hub.post("/login", json!({"password": "guess"})).await.0,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        hub.post("/login", json!({"password": "password1"})).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn other_websites_cannot_reach_in() {
    let hub = hub("");
    for host in ["evil.example", "localhost.evil.example", "evil.example:8720", ""] {
        assert_eq!(
            hub.call("GET", "/api/system", &[("host", host)], Body::empty()).await.0,
            StatusCode::FORBIDDEN,
            "{host}"
        );
    }
    for origin in ["https://evil.example", "null", "http://localhost:9999"] {
        let sent = hub
            .call("POST", "/api/verify/retry", &[("origin", origin)], Body::empty())
            .await;
        assert_eq!(sent.0, StatusCode::FORBIDDEN, "{origin}");
    }
    let own = hub
        .call(
            "POST",
            "/api/verify/retry",
            &[("origin", "http://localhost:8720")],
            Body::empty(),
        )
        .await;
    assert_eq!(own.0, StatusCode::OK);
    assert!(
        own.1["content-security-policy"]
            .to_str()
            .unwrap()
            .starts_with("default-src 'self'")
    );
}

#[test]
fn unsafe_settings_cannot_be_built() {
    let read = |pairs: &[(&str, &str)]| {
        let env: HashMap<_, _> = pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        Settings::read(|k| env.get(k).cloned()).err()
    };
    assert_eq!(read(&[("HUB_HOST", "0.0.0.0")]), Some(SettingsError::NeedPassword));
    assert_eq!(
        read(&[("HUB_HOST", "192.168.0.5"), ("HUB_PASSWORD", "short")]),
        Some(SettingsError::NeedPassword)
    );
    assert_eq!(read(&[("HUB_HOST", "0.0.0.0"), ("HUB_PASSWORD", "long enough")]), None);
    assert_eq!(read(&[("HUB_VLM_URL", "http://x")]), Some(SettingsError::HalfVlm));
    assert!(matches!(
        read(&[("HUB_PORT", "abc")]),
        Some(SettingsError::Bad("HUB_PORT", _))
    ));
    assert!(matches!(
        read(&[("HUB_TIMEZONE", "Mars")]),
        Some(SettingsError::Bad("HUB_TIMEZONE", _))
    ));
}
