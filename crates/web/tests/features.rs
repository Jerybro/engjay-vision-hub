//! 匯入標註、篩選影像、即時推送。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

mod common;

use std::io::{Cursor, Write};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::{As, camera, hub};
use serde_json::{Value, json};
use tokio_stream::StreamExt;
use tower::ServiceExt;

fn picture(light: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    let image = image::GrayImage::from_fn(320, 180, |x, y| image::Luma([light(x, y)]));
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn pack(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[tokio::test]
async fn labels_from_elsewhere_wait_for_review_and_can_be_filtered() {
    let hub = hub("");
    let me = As(&hub, String::new());
    let id = me.add("datasets", json!({"name": "帽", "classes": ["helmet"]})).await;
    let clear = picture(|x, y| ((x / 19 * 71 + y / 13 * 113) % 200) as u8 + 20);
    let dark = picture(|x, _| (x % 9) as u8);
    let packed = |classes: &str| {
        pack(&[
            ("data.yaml", format!("names: [{classes}]").as_bytes()),
            ("images/a.png", &clear),
            ("labels/a.txt", b"0 0.5 0.5 0.2 0.2"),
            ("images/../../b.png", &dark),
            ("images/c.png", b"not a picture"),
        ])
    };
    let send = async |data: Vec<u8>| {
        let path = format!("/api/datasets/{id}/import");
        let (status, _, body) = hub.call("POST", &path, &[], Body::from(data)).await;
        (status, serde_json::from_slice::<Value>(&body).unwrap())
    };
    let (status, reply) = send(packed("vest")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(reply["message"].as_str().unwrap().contains("vest"), "{reply}");

    let (status, reply) = send(packed("helmet")).await;
    assert_eq!(status, StatusCode::OK, "{reply}");
    assert_eq!(
        (&reply["added"], &reply["same"], &reply["failed"]),
        (&json!(2), &json!(0), &json!(1))
    );
    assert_eq!(send(packed("helmet")).await.1["same"], 2, "再匯一次不會重複");
    assert_eq!(send(b"broken".to_vec()).await.0, StatusCode::BAD_REQUEST);
    let left = std::fs::read_dir(hub.folder.path().join("exports")).unwrap().count();
    assert_eq!(left, 0, "壓縮檔用完要清掉");

    let shown = async |filter: &str| {
        let got = me.get(&format!("/api/datasets/{id}/samples?{filter}")).await.1;
        let items = got["items"].as_array().unwrap().clone();
        items
            .iter()
            .map(|s| (s["state"].clone(), s["quality"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(shown("class=helmet").await, [(json!("labeled"), json!(""))]);
    assert_eq!(shown("unclear=true").await, [(json!("new"), json!("太暗"))]);
    assert_eq!(shown("class=other").await, []);
    assert_eq!(shown("").await.len(), 2);
}

/// 讀到收到指定的字，或時間到。
async fn hear(body: Body, wanted: &str, limit: Duration) -> String {
    let mut stream = body.into_data_stream();
    let mut all = String::new();
    let read = async {
        while let Some(Ok(piece)) = stream.next().await {
            all.push_str(std::str::from_utf8(&piece).unwrap());
            if all.contains(wanted) {
                break;
            }
        }
    };
    tokio::time::timeout(limit, read).await.ok();
    all
}

#[tokio::test]
async fn new_alarms_are_pushed_only_to_people_who_may_see_them() {
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let one = admin.add("sites", json!({"name": "一廠"})).await;
    let two = admin.add("sites", json!({"name": "二廠"})).await;
    let device = admin.get("/api/system").await.1["devices"][0]["id"].clone();
    let mut door = camera("鍋爐", one);
    door["device"] = device;
    door["channel"] = json!("1");
    admin.add("cameras", door).await;
    let guard = json!({"name": "乙", "password": "password2", "role": "viewer", "sites": [two]});
    assert_eq!(admin.post("/api/users", guard).await.0, StatusCode::OK);
    let other = hub.login("乙", "password2").await;

    let open = async |cookie: &str, last: Option<&str>| {
        let mut ask = Request::builder()
            .uri("/api/events/stream")
            .header("host", "localhost:8720")
            .header("cookie", cookie);
        if let Some(last) = last {
            ask = ask.header("last-event-id", last);
        }
        let reply = hub.app.clone().oneshot(ask.body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        reply.into_body()
    };
    hub.alarm(1).await; // 接上之前的不補送
    let (mine, theirs) = (open(&admin.1, None).await, open(&other.1, None).await);
    hub.alarm(2).await;
    let (mine, theirs) = tokio::join!(
        hear(mine, "event: alarm", Duration::from_secs(5)),
        hear(theirs, "event: alarm", Duration::from_secs(3))
    );
    assert!(mine.contains("鍋爐區1") && mine.contains("id: 2\n"), "{mine}");
    assert_eq!(mine.matches("event: alarm").count(), 1, "{mine}");
    assert!(!theirs.contains("alarm"), "別的地點看不到：{theirs}");

    let again = hear(open(&admin.1, Some("0")).await, "id: 2\n", Duration::from_secs(5)).await;
    assert_eq!(again.matches("event: alarm").count(), 2, "重接時補上漏掉的");
}
