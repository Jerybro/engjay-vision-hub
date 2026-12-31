//! 用真的 ffmpeg 跑一台測試攝影機：即時畫面、錄影、剪片段、收進資料集、匯出。
#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::string_slice,
    reason = "測試裡出錯就該停"
)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::{As, camera, hub, task};
use serde_json::json;
use tokio_stream::StreamExt;
use tower::ServiceExt;

const OK: StatusCode = StatusCode::OK;

#[tokio::test(flavor = "multi_thread")]
async fn a_camera_from_live_view_to_dataset() {
    let hub = hub("");
    let me = As(&hub, String::new());
    let site = me.add("sites", json!({"name": "一廠"})).await;
    let mut body = camera("測試", site);
    body["url"] = json!("demo:1");
    body["record"] = json!(true);
    let id = me.add("cameras", body).await;

    // 即時畫面：編號、長度、JPEG
    let request = Request::get(format!("/api/live?cameras={id},999"))
        .header("host", "localhost")
        .body(Body::empty())
        .unwrap();
    let mut live = hub
        .app
        .clone()
        .oneshot(request)
        .await
        .unwrap()
        .into_body()
        .into_data_stream();
    let frame = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let part = live.next().await.unwrap().unwrap();
            assert_eq!(part[..4], (id as u32).to_le_bytes(), "只會有自己要的攝影機");
            if part.len() > 8 {
                return part;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(
        u32::from_le_bytes(frame[4..8].try_into().unwrap()) as usize,
        frame.len() - 8
    );
    assert!(frame[8..].starts_with(b"\xff\xd8"));
    drop(live);
    assert_eq!(me.get("/api/cameras/health").await.1[id.to_string()]["up"], true);
    assert_eq!(me.get(&format!("/api/cameras/{id}/frame")).await.0, OK);
    let tried = me.post("/api/cameras/test", json!({"url": "demo:2"})).await;
    assert!(
        tried.1["image"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg;base64,")
    );
    for risky in ["file:///etc/passwd", "video:../../x", "concat:a|b"] {
        assert_eq!(
            me.post("/api/cameras/test", json!({"url": risky})).await.0,
            StatusCode::BAD_REQUEST,
            "{risky}"
        );
    }

    // 收進資料集、標註、審核、匯出
    let set = me
        .add("datasets", json!({"name": "測試集", "classes": ["person"]}))
        .await;
    let take = json!({"camera": id});
    assert_eq!(
        me.post(&format!("/api/datasets/{set}/samples/take"), take).await.1["new"],
        true
    );
    let sample = me.get(&format!("/api/datasets/{set}/samples")).await.1["items"][0].clone();
    let path = format!("/api/samples/{}", sample["id"]);
    let boxes = |class: &str, w: f64| json!([{"class": class, "x": 0.5, "y": 0.5, "w": w, "h": 0.5}]);
    let label = |expected: &str, state: &str, boxes: serde_json::Value| json!({"expected": expected, "state": state, "boxes": boxes});
    let state = sample["state"].as_str().unwrap();
    assert_eq!(
        me.put(&path, label(state, "labeled", boxes("person", 0.6))).await.0,
        StatusCode::BAD_REQUEST,
        "框超出畫面"
    );
    assert_eq!(
        me.put(&path, label(state, "labeled", boxes("cat", 0.2))).await.0,
        StatusCode::BAD_REQUEST,
        "沒有這個類別"
    );
    assert_eq!(
        me.put(&path, label(state, "approved", boxes("person", 0.2))).await.0,
        StatusCode::BAD_REQUEST,
        "沒送審不能通過"
    );
    assert_eq!(
        me.get(&format!("/api/datasets/{set}/export.zip")).await.0,
        StatusCode::BAD_REQUEST,
        "還沒有審核通過的"
    );
    assert_eq!(me.put(&path, label(state, "labeled", boxes("person", 0.2))).await.0, OK);
    assert_eq!(
        me.put(&path, label("labeled", "approved", boxes("person", 0.3)))
            .await
            .0,
        StatusCode::BAD_REQUEST,
        "審核時不能順便改"
    );
    assert_eq!(
        me.put(&path, label("labeled", "approved", boxes("person", 0.2)))
            .await
            .0,
        OK
    );
    let (status, _, zip) = hub
        .call("GET", &format!("/api/datasets/{set}/export.zip"), &[], Body::empty())
        .await;
    assert_eq!(status, OK);
    let text = String::from_utf8_lossy(&zip);
    assert!(text.contains("data.yaml") && text.contains("0 0.600000 0.750000 0.200000 0.500000"));

    // 還有任務、還有攝影機時不能刪
    let watching = me.add("tasks", task(id)).await;
    assert_eq!(
        me.delete(&format!("/api/docs/cameras/{id}")).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(me.delete(&format!("/api/docs/tasks/{watching}")).await.0, OK);

    // 停掉時最後一段錄影也要登記；之後可以跳著播、剪片段
    let app = Arc::clone(&hub.hub);
    tokio::time::sleep(Duration::from_secs(2)).await;
    tokio::task::spawn_blocking(move || app.stop()).await.unwrap();
    let recordings = me
        .get(&format!(
            "/api/recordings?camera={id}&from={}&to={}",
            now() - 600,
            now() + 60
        ))
        .await
        .1;
    let first = &recordings[0];
    let video = format!("/api/recordings/{}/video", first["id"]);
    let (status, head, part) = hub.call("GET", &video, &[("range", "bytes=0-99")], Body::empty()).await;
    assert_eq!((status, part.len()), (StatusCode::PARTIAL_CONTENT, 100), "{recordings}");
    assert_eq!(head["content-type"], "video/mp4");
    let (from, to) = (first["start"].as_i64().unwrap(), first["end"].as_i64().unwrap());
    let cut = json!({"name": "片段", "camera": id, "from": from, "to": from.max(to - 1) + 1});
    let (status, clip) = me.post("/api/clips", cut).await;
    assert_eq!(status, OK, "{clip}");
    let (_, head, clip) = hub
        .call(
            "GET",
            &format!("/api/clips/{}/video?download", clip["id"]),
            &[],
            Body::empty(),
        )
        .await;
    assert!(clip.len() > 1000 && head["content-disposition"].to_str().unwrap().contains(".mp4"));
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

#[tokio::test]
async fn bad_uploads_leave_nothing_behind() {
    let hub = hub("");
    let send = |path: &'static str, body: &'static [u8]| hub.call("POST", path, &[], Body::from(body));
    assert_eq!(
        send("/api/models?name=x&classes=a", b"not a model").await.0,
        StatusCode::BAD_REQUEST
    );
    for bad in ["/api/videos/..%2Fx.mp4", "/api/videos/a.exe", "/api/videos/.mp4"] {
        assert_eq!(send(bad, b"x").await.0, StatusCode::BAD_REQUEST, "{bad}");
    }
    let left = |name: &str| std::fs::read_dir(hub.folder.path().join(name)).unwrap().count();
    assert_eq!((left("models"), left("videos")), (0, 0));
    assert_eq!(send("/api/videos/a.mp4", b"x").await.0, OK);
    assert_eq!(
        send("/api/videos/a.mp4", b"y").await.0,
        StatusCode::BAD_REQUEST,
        "不蓋掉同名的"
    );
}
