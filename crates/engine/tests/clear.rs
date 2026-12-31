//! 畫面一直太暗的攝影機要發警報，清楚的和沒開檢查的不發。
#![allow(clippy::unwrap_used, reason = "測試裡出錯就該停")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use engine::{Engine, Options};
use model::{Camera, Site, kinds};
use serde_json::json;
use store::{Filter, Store};

#[test]
fn a_dark_camera_is_reported() {
    let folder = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(folder.path(), chrono_tz::Asia::Taipei).unwrap());
    for (name, picture) in [("dark", "color=c=black:"), ("clear", "testsrc2=")] {
        let done = std::process::Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i"])
            .arg(format!("{picture}size=640x360:rate=5"))
            .args(["-t", "5", "-pix_fmt", "yuv420p"])
            .arg(folder.path().join(format!("videos/{name}.mp4")))
            .status()
            .unwrap();
        assert!(done.success());
    }
    let site = Site {
        name: "一廠".into(),
        note: String::new(),
        plan: None,
    };
    let site = store.add_doc(&site, 0).unwrap();
    for (name, video, clear) in [("暗的", "dark", true), ("清楚", "clear", true), ("沒開", "dark", false)] {
        let camera =
            json!({"name": name, "site": site, "url": format!("video:{video}.mp4"), "active": true, "clear": clear});
        let camera: Camera = serde_json::from_value(camera).unwrap();
        store.add_doc(&camera, 0).unwrap();
    }
    let options = Options {
        ffmpeg: "ffmpeg".into(),
        public_url: String::new(),
    };
    let engine = Engine::start(Arc::clone(&store), None, options);
    let started = Instant::now();
    let told = loop {
        let told = store.events(&Filter::default(), 10, None).unwrap();
        if !told.is_empty() || started.elapsed() > Duration::from_secs(100) {
            break told;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(started.elapsed() >= Duration::from_secs(55), "不到一分鐘不該發");
    engine.stop();
    let told: Vec<_> = told
        .iter()
        .map(|e| (e.kind.as_str(), e.channel_name.as_str()))
        .collect();
    assert_eq!(told, [(kinds::CAMERA_UNCLEAR, "暗的")]);
}
