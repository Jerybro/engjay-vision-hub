#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

mod common;

use std::collections::HashMap;

use axum::body::Body;
use axum::http::StatusCode;
use common::hub;
use serde_json::json;
use store::Store;
use web::{App, Settings, SettingsError, StartError};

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
    let judged = json!({"expected": "open", "status": "false_alarm"});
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
    // 從登記路徑的原始碼抓全部的路徑，新加的也會測到
    let source = include_str!("../src/api/mod.rs");
    let paths: Vec<&str> = source
        .split(".at(\"")
        .skip(1)
        .filter_map(|s| s.split('"').next())
        .collect();
    assert!(paths.len() > 50, "只找到 {} 條", paths.len());
    for path in paths.into_iter().filter(|p| *p != "/") {
        let path = path
            .replace("{kind}", "cameras")
            .replace("{id}", "1")
            .replace("{name}", "a.mp4");
        for method in ["GET", "POST", "PUT", "DELETE"] {
            let (status, _, _) = hub.call(method, &path, &[], Body::empty()).await;
            assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
        }
    }
    assert_eq!(hub.call("GET", "/", &[], Body::empty()).await.1["location"], "/login");
    for forged in [
        "hub_session=",
        "hub_session=x",
        "hub_session=00",
        "other=1; hub_session=zz",
    ] {
        let (status, _) = hub.json("GET", "/api/system", forged, json!(null)).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let body = Body::from(json!({"name": "admin", "password": "password1"}).to_string());
    let (_, head, _) = hub
        .call("POST", "/login", &[("content-type", "application/json")], body)
        .await;
    let cookie = head["set-cookie"].to_str().unwrap();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    let admin = hub.login("admin", "password1").await;
    assert_eq!(admin.get("/api/system").await.0, StatusCode::OK);
    assert_eq!(admin.post("/api/logout", json!({})).await.0, StatusCode::OK);
    assert_eq!(
        admin.get("/api/system").await.0,
        StatusCode::UNAUTHORIZED,
        "登出後不能再用"
    );
}

#[tokio::test]
async fn guessing_passwords_is_slowed_down() {
    let hub = hub("password1");
    for name in ["admin", "沒有這個人"] {
        for _ in 0..10 {
            let (status, body) = hub.post("/login", json!({"name": name, "password": "guess"})).await;
            assert_eq!(
                (status, &body["message"]),
                (StatusCode::UNAUTHORIZED, &json!("帳號或密碼不對"))
            );
        }
        let (status, _) = hub.post("/login", json!({"name": name, "password": "password1"})).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    }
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

#[tokio::test]
async fn opening_to_the_network_needs_an_account() {
    let start = |password: &str| {
        let folder = tempfile::tempdir().unwrap();
        let env = HashMap::from([
            ("HUB_HOST", "0.0.0.0".to_owned()),
            ("HUB_PASSWORD", password.to_owned()),
        ]);
        let settings = Settings::read(|k| env.get(k).cloned())
            .unwrap()
            .with_data(folder.path().into());
        let store = Store::open(settings.data(), settings.zone()).unwrap();
        App::new(settings, store).err()
    };
    assert!(matches!(start(""), Some(StartError::NeedPassword)));
    assert!(matches!(start("short"), Some(StartError::Account(_))));
    assert!(start("long enough").is_none());
}

#[tokio::test]
async fn picked_alarms_download_with_pictures() {
    let hub = hub("");
    hub.alarm(1).await;
    hub.alarm(2).await;
    let (status, _, bytes) = hub
        .call("GET", "/api/events/pack.zip?ids=1,2", &[], Body::empty())
        .await;
    assert_eq!(status, StatusCode::OK);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
    assert_eq!(names, ["1.jpg", "2.jpg", "警報.csv"]);
    let mut table = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("警報.csv").unwrap(), &mut table).unwrap();
    assert_eq!(table.lines().count(), 3);
    for nothing in ["", "x"] {
        let path = format!("/api/events/pack.zip?ids={nothing}");
        assert_eq!(hub.get(&path).await.0, StatusCode::BAD_REQUEST);
    }
}
