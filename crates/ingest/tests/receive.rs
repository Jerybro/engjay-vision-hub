#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use chrono_tz::Asia::Taipei;
use ingest::{read, receive};
use serde_json::{Value, json};
use store::Store;

const NOW: i64 = 1_798_171_200; // 2026-12-25 12:00 台北

fn alarm() -> Value {
    let picture = BASE64_STANDARD.encode(b"\xff\xd8\xff picture");
    json!({"alarm_id": 7, "algo_model": "EnterArea", "channel_id": 3, "channel_name": "碼頭", "capture_time": NOW, "BigImageData": picture})
}

fn with(key: &str, value: Value) -> Value {
    let mut item = alarm();
    item[key] = value;
    item
}

fn reasons(item: &Value) -> Vec<String> {
    read(item, NOW, Taipei).unwrap_err()
}

#[test]
fn a_good_alarm_is_understood() {
    let draft = read(&alarm(), NOW, Taipei).unwrap();
    assert_eq!(
        (draft.source_id.as_str(), draft.channel_id.as_str(), draft.happened_at),
        ("7", "3", NOW)
    );
    assert!(draft.image.is_ok());
}

#[test]
fn all_time_spellings_mean_the_same_moment() {
    for time in [
        json!(NOW),
        json!(NOW * 1000),
        json!(NOW.to_string()),
        json!("2026-12-25 12:00:00"),
        json!("2026-12-25T04:00:00Z"),
        json!("2026-12-25T12:00:00+08:00"),
        json!("2026/12/25 12:00:00"),
    ] {
        assert_eq!(
            read(&with("capture_time", time.clone()), NOW, Taipei)
                .unwrap()
                .happened_at,
            NOW,
            "{time}"
        );
    }
}

#[test]
fn doubtful_values_are_never_guessed() {
    for (key, value) in [
        ("capture_time", json!("昨天")),
        ("capture_time", json!(5)),
        ("capture_time", json!(NOW + 3 * 86400)),
        ("capture_time", json!("99999999999999999999")),
        ("capture_time", Value::Null),
        ("alarm_time", json!(NOW - 60)),
        ("channel_id", json!("")),
        ("channel_id", json!([1])),
        ("alarm_type", json!("FireDetection")),
        ("alarm_id", json!({"a": 1})),
        ("channel_name", json!("長".repeat(201))),
    ] {
        assert_eq!(reasons(&with(key, value.clone())).len(), 1, "{key}={value}");
    }
}

#[test]
fn bad_image_keeps_the_alarm_and_says_why() {
    for bad in [
        json!("不是圖"),
        json!(BASE64_STANDARD.encode("<svg onload=x>")),
        json!("data:nothing"),
    ] {
        assert!(read(&with("BigImageData", bad), NOW, Taipei).unwrap().image.is_err());
    }
    let mut linked = with("big_picture_url", json!("/pic/1.jpg"));
    linked["BigImageData"] = Value::Null;
    assert!(read(&linked, NOW, Taipei).unwrap().image.unwrap_err().contains("連結"));
}

#[test]
fn unknown_formats_go_to_pending_with_the_field_names() {
    assert!(reasons(&json!({"EventType": "Heartbeat"}))[0].contains("EventType"));
    assert_eq!(reasons(&json!(5)).len(), 1);
}

#[test]
fn one_bad_item_does_not_hurt_the_others() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), Taipei).unwrap();
    store.add_device("d", NOW).unwrap();
    let body = json!([alarm(), {"x": "y".repeat(5000)}, alarm()]).to_string();
    let receipt = receive(&store, 1, body.as_bytes(), NOW).unwrap();
    assert_eq!(
        (receipt.saved.len(), receipt.repeated.len(), receipt.pending),
        (1, 1, 1)
    );
    assert!(store.pending(9).unwrap()[0].raw.len() < 300, "長內容要縮短");
}

#[test]
fn broken_bodies_never_crash() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), Taipei).unwrap();
    store.add_device("d", NOW).unwrap();
    let deep = "[".repeat(100_000);
    for body in [
        &b""[..],
        b"\xff\xfe",
        b"{",
        br#"{"kind":"\ud800"}"#,
        deep.as_bytes(),
        "字".repeat(300).as_bytes(),
    ] {
        assert_eq!(receive(&store, 1, body, NOW).unwrap().pending, 1);
    }
}

#[test]
fn resending_without_an_id_is_still_one_alarm() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), Taipei).unwrap();
    store.add_device("d", NOW).unwrap();
    let body = json!({"kind": "FireDetection", "channel_id": "a", "time": NOW}).to_string();
    assert_eq!(receive(&store, 1, body.as_bytes(), NOW).unwrap().saved.len(), 1);
    assert_eq!(receive(&store, 1, body.as_bytes(), NOW + 9).unwrap().repeated.len(), 1);
}
