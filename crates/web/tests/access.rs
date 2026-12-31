//! 限定地點的人看不到別處的東西，祕密不外流。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

mod common;

use axum::body::Body;
use axum::http::StatusCode;
use common::{As, Hub, camera, hub};
use serde_json::{Value, json};

const OK: StatusCode = StatusCode::OK;

async fn member<'a>(hub: &'a Hub, admin: &As<'_>, role: &str, sites: Value) -> As<'a> {
    let name = format!("{role}{sites}");
    let new = json!({"name": name, "password": "password2", "role": role, "sites": sites});
    assert_eq!(admin.post("/api/users", new).await.0, OK);
    hub.login(&name, "password2").await
}

async fn device(admin: &As<'_>) -> Value {
    admin.get("/api/system").await.1["devices"][0]["id"].clone()
}

fn png(shade: u8) -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([shade, 0, 0]))
        .write_to(&mut out, image::ImageFormat::Png)
        .unwrap();
    out.into_inner()
}

/// 二廠的警報影像收進資料集後，只能看一廠的檢視者也看得到。
#[tokio::test]
async fn site_viewer_cannot_open_dataset_pictures_of_another_site() {
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let device = device(&admin).await;
    let one = admin.add("sites", json!({"name": "一廠"})).await;
    let two = admin.add("sites", json!({"name": "二廠"})).await;
    let mut body = camera("二廠大門", two);
    body["device"] = device;
    body["channel"] = json!("2");
    admin.add("cameras", body).await;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let picture = base64_of(&png(200));
    let sent = json!({"alarm_id": 1, "algo_model": "FireDetection", "channel_id": 2, "capture_time": now, "BigImageData": picture});
    assert_eq!(hub.post(&format!("/ingest/{}", hub.token), sent).await.0, OK);
    let set = admin
        .add("datasets", json!({"name": "集", "classes": ["person"]}))
        .await;
    let took = admin
        .post(&format!("/api/datasets/{set}/samples/take"), json!({"event": 1}))
        .await;
    assert_eq!(took.0, OK, "{}", took.1);

    let viewer = member(&hub, &admin, "viewer", json!([one])).await;
    assert_eq!(
        viewer.get("/api/events/1/image").await.0,
        StatusCode::NOT_FOUND,
        "同一張圖從警報看是擋的"
    );
    let (status, _, bytes) = hub
        .call("GET", "/api/samples/1/image", &[("cookie", &viewer.1)], Body::empty())
        .await;
    assert_ne!(
        (status, bytes.len()),
        (OK, png(200).len()),
        "從資料集卻看得到二廠的影像"
    );
}

fn base64_of(data: &[u8]) -> String {
    use base64::Engine as _;
    base64::prelude::BASE64_STANDARD.encode(data)
}

/// 一廠的管理者把自己攝影機的「對應裝置通道」改成二廠的，二廠之後的警報就全跑到一廠。
#[tokio::test]
async fn site_manager_cannot_take_over_another_sites_alarms() {
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let device = device(&admin).await;
    let one = admin.add("sites", json!({"name": "一廠"})).await;
    let two = admin.add("sites", json!({"name": "二廠"})).await;
    let mine = admin.add("cameras", camera("一廠大門", one)).await;
    let mut body = camera("二廠鍋爐", two);
    body["device"] = device.clone();
    body["channel"] = json!("2");
    admin.add("cameras", body).await;
    let thief = member(&hub, &admin, "manager", json!([one])).await;
    let victim = member(&hub, &admin, "operator", json!([two])).await;

    let mut body = camera("一廠大門", one);
    body["device"] = device;
    body["channel"] = json!("2");
    let changed = thief
        .put(
            &format!("/api/docs/cameras/{mine}"),
            json!({"version": 1, "body": body}),
        )
        .await;
    hub.alarm_at(1, 2).await; // 二廠鍋爐的明火警報
    let seen = (
        thief.get("/api/events").await.1["total"].clone(),
        victim.get("/api/events").await.1["total"].clone(),
    );
    assert_eq!(
        seen,
        (json!(0), json!(1)),
        "（一廠看到, 二廠看到）；改設定的回應 {changed:?}"
    );
}

/// 沒歸給任何攝影機的警報只給看得到全部的人；場區管理者加一台自己的攝影機就能全部領走。
#[tokio::test]
async fn site_manager_cannot_claim_unassigned_alarms() {
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let device = device(&admin).await;
    let one = admin.add("sites", json!({"name": "一廠"})).await;
    hub.alarm_at(1, 9).await;
    let thief = member(&hub, &admin, "manager", json!([one])).await;
    assert_eq!(thief.get("/api/events/1").await.0, StatusCode::NOT_FOUND);
    let mut body = camera("空的", one);
    body["device"] = device;
    body["channel"] = json!("9");
    thief.post("/api/docs/cameras", body).await;
    assert_eq!(thief.get("/api/events/1/image").await.0, StatusCode::NOT_FOUND);
}

/// 通知種類從 LINE 改成郵件時，星號被換成舊的 LINE 權杖，郵件主機由改的人指定。
#[tokio::test]
async fn changing_channel_type_cannot_carry_the_old_secret_to_a_new_host() {
    let hub = hub("");
    let me = As(&hub, String::new());
    let route = json!({"severity": "low"});
    let line = json!({"name": "通知", "active": false, "quiet": 0, "route": route, "net": {"type": "line", "token": "line-s3cret", "to": "U1"}});
    let id = me.add("channels", line).await;
    let dots = me.get("/api/docs/channels").await.1[0]["body"]["net"]["token"].clone();
    let mail = json!({"name": "通知", "active": false, "quiet": 0, "route": route,
        "net": {"type": "email", "host": "mail.evil", "port": 465, "user": "u", "password": dots, "from": "a@x", "to": ["b@x"]}});
    let (status, _) = me
        .put(&format!("/api/docs/channels/{id}"), json!({"version": 1, "body": mail}))
        .await;
    let store = store::Store::open(hub.folder.path(), chrono_tz::Asia::Taipei).unwrap();
    let kept = serde_json::to_string(&store.doc::<model::Channel>(id).unwrap().body.net).unwrap();
    assert!(
        !(kept.contains("mail.evil") && kept.contains("line-s3cret")),
        "回 {status}，存成 {kept}"
    );
}

/// 很多 HTTP 攝影機的帳密寫在問號後面；最低身分的檢視者讀得到。
#[tokio::test]
async fn camera_passwords_in_the_query_are_hidden_too() {
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let site = admin.add("sites", json!({"name": "一廠"})).await;
    for (name, url) in [
        ("問號後", "http://10.0.0.9/video.cgi?user=admin&pwd=s3cret"),
        ("密碼有斜線", "rtsp://admin:s3cret/x@10.0.0.9/live"),
    ] {
        let mut body = camera(name, site);
        body["active"] = json!(false);
        body["url"] = json!(url);
        admin.add("cameras", body).await;
    }
    let viewer = member(&hub, &admin, "viewer", json!([])).await;
    let shown = viewer.get("/api/docs/cameras").await.1;
    let leaked: Vec<&Value> = shown
        .as_array()
        .unwrap()
        .iter()
        .map(|c| &c["body"]["url"])
        .filter(|u| u.as_str().unwrap().contains("s3cret"))
        .collect();
    assert!(leaked.is_empty(), "檢視者看得到：{leaked:?}");
}

/// 畫面上是 rtsp://***@…，只改路徑再存，密碼就被「***」蓋掉，也沒有說。
#[tokio::test]
async fn changing_only_the_path_does_not_silently_destroy_the_password() {
    let hub = hub("");
    let me = As(&hub, String::new());
    let site = me.add("sites", json!({"name": "一廠"})).await;
    let mut body = camera("大門", site);
    body["active"] = json!(false);
    body["url"] = json!("rtsp://user:s3cret@10.0.0.9/live");
    let id = me.add("cameras", body).await;
    let mut shown = me.get("/api/docs/cameras").await.1[0].clone();
    shown["body"]["url"] = json!(shown["body"]["url"].as_str().unwrap().replace("/live", "/live2"));
    let (status, _) = me
        .put(
            &format!("/api/docs/cameras/{id}"),
            json!({"version": shown["version"], "body": shown["body"]}),
        )
        .await;
    let store = store::Store::open(hub.folder.path(), chrono_tz::Asia::Taipei).unwrap();
    let kept = store.doc::<model::Camera>(id).unwrap().body.url;
    assert!(kept.contains("s3cret"), "回 {status}，存成 {kept}");
}

/// 上傳的「影片」其實是 DASH 清單，ffmpeg 就去開 videos 資料夾外的檔案。
#[tokio::test(flavor = "multi_thread")]
async fn an_uploaded_video_cannot_open_files_outside_its_folder() {
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let one = admin.add("sites", json!({"name": "一廠"})).await;
    let thief = member(&hub, &admin, "manager", json!([one])).await;
    // 別的地點剪出來的片段
    let secret = hub.folder.path().join("clips").join("2-1798171200-1798171300.mp4");
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=red:size=320x240:rate=10",
            "-t",
            "2",
            "-c:v",
            "libx264",
        ])
        .arg(&secret)
        .status()
        .unwrap();
    assert!(made.success());
    let list = r#"<?xml version="1.0"?>
<MPD xmlns="urn:mpeg:dash:schema:mpd:2011" type="static" mediaPresentationDuration="PT2S" profiles="urn:mpeg:dash:profile:isoff-on-demand:2011">
<Period><AdaptationSet mimeType="video/mp4" contentType="video">
<Representation id="1" bandwidth="1000" codecs="avc1.42c01e" width="320" height="240"><BaseURL>../clips/2-1798171200-1798171300.mp4</BaseURL></Representation></AdaptationSet></Period></MPD>"#;
    let sent = hub
        .call(
            "POST",
            "/api/videos/evil.mp4",
            &[("cookie", &thief.1)],
            Body::from(list),
        )
        .await;
    assert_eq!(sent.0, OK);
    let (status, reply) = thief.post("/api/cameras/test", json!({"url": "video:evil.mp4"})).await;
    let shown = reply["image"].as_str().unwrap_or_default().len();
    assert_ne!(status, OK, "拿到 videos 外面那個檔案的畫面（{shown} 個字的 JPEG）");
}

/// 上傳的影片沒有地點：只管一廠的人列得出、也看得到別的地點上傳的現場影片。
#[tokio::test(flavor = "multi_thread")]
async fn site_manager_cannot_watch_videos_used_by_another_site() {
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let one = admin.add("sites", json!({"name": "一廠"})).await;
    let two = admin.add("sites", json!({"name": "二廠"})).await;
    let film = hub.folder.path().join("made.mp4");
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=red:size=320x240:rate=10",
            "-t",
            "2",
            "-c:v",
            "libx264",
        ])
        .arg(&film)
        .status()
        .unwrap();
    assert!(made.success());
    let sent = hub
        .call(
            "POST",
            "/api/videos/hall2.mp4",
            &[("cookie", &admin.1)],
            Body::from(std::fs::read(&film).unwrap()),
        )
        .await;
    assert_eq!(sent.0, OK);
    let mut body = camera("二廠大廳", two);
    body["active"] = json!(false);
    body["url"] = json!("video:hall2.mp4");
    let other = admin.add("cameras", body).await;
    let thief = member(&hub, &admin, "manager", json!([one])).await;
    assert_eq!(
        thief.get(&format!("/api/cameras/{other}/frame")).await.0,
        StatusCode::NOT_FOUND
    );
    let listed = thief.get("/api/videos").await.1;
    let (status, _) = thief.post("/api/cameras/test", json!({"url": "video:hall2.mp4"})).await;
    assert_ne!(status, OK, "列得出 {listed}，而且拿得到畫面");
}
