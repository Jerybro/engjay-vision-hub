//! 刪除、改地點、轉正照片：回覆成功就要真的做到。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

mod common;

use axum::http::StatusCode;
use common::{As, camera, hub};
use model::Clip;
use serde_json::{Value, json};
use store::Store;

const OK: StatusCode = StatusCode::OK;

/// 回放頁刪片段前的說明寫「檔案也會刪掉」。
#[tokio::test]
async fn deleting_a_clip_deletes_the_file() {
    let hub = hub("");
    let me = As(&hub, String::new());
    let site = me.add("sites", json!({"name": "一廠"})).await;
    let camera = me.add("cameras", camera("大門", site)).await;
    let store = Store::open(hub.folder.path(), chrono_tz::Asia::Taipei).unwrap();
    let file = hub.folder.path().join("clips").join("a.mp4");
    std::fs::write(&file, b"video").unwrap();
    let clip = Clip {
        name: "證據".into(),
        camera,
        start: 0,
        end: 10,
        file: "a.mp4".into(),
        who: "我".into(),
    };
    let id = store.add_doc(&clip, 0).unwrap();
    assert_eq!(me.delete(&format!("/api/docs/clips/{id}")).await.0, OK);
    assert!(!file.exists(), "片段刪掉了，影片檔還在 {}", file.display());
}

/// 工單編輯表單對沒有警報的工單會顯示「地點」選單；存檔回「已儲存」。
#[tokio::test]
async fn an_order_can_be_moved_to_another_site() {
    let hub = hub("");
    let me = As(&hub, String::new());
    let one = me.add("sites", json!({"name": "一廠"})).await;
    let two = me.add("sites", json!({"name": "二廠"})).await;
    let mut order = json!({"title": "修護欄", "owner": "我", "state": "todo", "site": one});
    let id = me.add("orders", order.clone()).await;
    order["site"] = json!(two);
    let (status, _) = me
        .put(&format!("/api/docs/orders/{id}"), json!({"version": 1, "body": order}))
        .await;
    assert_eq!(status, OK);
    let all = me.get("/api/docs/orders").await.1;
    let saved: &Value = all.as_array().unwrap().iter().find(|o| o["id"] == id).unwrap();
    assert_eq!(saved["body"]["site"], two, "回覆成功，地點卻沒改");
}

/// 手機直拍的照片：畫面上是直的，匯出時寬高和框也要是直的。
#[tokio::test]
async fn a_rotated_phone_picture_has_the_size_people_see() {
    let hub = hub("");
    let me = As(&hub, String::new());
    let set = me.add("datasets", json!({"name": "集", "classes": ["person"]})).await;
    // 64×32 的 JPEG，加上「要轉 90 度」的 EXIF；所有瀏覽器都顯示成 32×64
    let mut plain = Vec::new();
    image::RgbImage::new(64, 32)
        .write_to(&mut std::io::Cursor::new(&mut plain), image::ImageFormat::Jpeg)
        .unwrap();
    let mut turned = plain[..2].to_vec();
    turned.extend(b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0");
    turned.extend(&plain[2..]);
    let (status, _, reply) = hub
        .call(
            "POST",
            &format!("/api/datasets/{set}/samples/upload"),
            &[("content-type", "image/jpeg")],
            turned.into(),
        )
        .await;
    assert_eq!(status, OK, "{}", String::from_utf8_lossy(&reply));
    let sample = me.get(&format!("/api/datasets/{set}/samples")).await.1["items"][0].clone();
    assert_eq!(
        (&sample["width"], &sample["height"]),
        (&json!(32), &json!(64)),
        "標註的人看到的是直的，存成橫的"
    );
}
