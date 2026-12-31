//! 當機、刪攝影機之後的錄影，以及一個壞掉的通知。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use engine::{Engine, Options};
use model::docs::{Channel, Net, Route};
use model::{Camera, Draft, Severity};
use serde_json::json;
use store::Store;

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() as i64
}

fn open() -> (tempfile::TempDir, Arc<Store>) {
    let folder = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(folder.path(), chrono_tz::Asia::Taipei).unwrap());
    (folder, store)
}

fn camera(store: &Store) -> i64 {
    let body = json!({"name": "走道", "site": 1, "active": false, "record": true, "keep_days": 7});
    store
        .add_doc(&serde_json::from_value::<Camera>(body).unwrap(), 0)
        .unwrap()
}

fn options() -> Options {
    Options {
        ffmpeg: "ffmpeg".into(),
        public_url: String::new(),
    }
}

/// 攝影機刪掉之後，它的錄影不再照保留天數清掉，畫面上也打不開。
#[test]
fn recordings_of_a_deleted_camera_still_expire() {
    let (_f, store) = open();
    let id = camera(&store);
    let file = format!("{id}/old.mp4");
    std::fs::create_dir_all(store.recording_file(&id.to_string())).unwrap();
    std::fs::write(store.recording_file(&file), b"x").unwrap();
    let end = now() - 400 * 86_400; // 早就過了 365 天的上限
    store.add_recording(id, end - 60, end, &file, 1).unwrap();
    store.remove_doc::<Camera>(id).unwrap();
    let engine = Engine::start(Arc::clone(&store), None, options());
    std::thread::sleep(Duration::from_secs(14)); // 整理每 5 秒一次
    engine.stop();
    assert!(!store.recording_file(&file).exists(), "400 天前的錄影還在硬碟上");
}

/// 程式被強制結束時，ffmpeg 寫好、但還沒登記的錄影會留在資料夾。重開後要認回來或清掉。
#[test]
fn files_left_by_a_crash_are_recovered_or_removed() {
    let (_f, store) = open();
    let id = camera(&store);
    let folder = store.recording_file(&id.to_string());
    std::fs::create_dir_all(&folder).unwrap();
    let run = (now() - 3600) * 1000;
    let left = folder.join(format!("{run}-000000.mp4"));
    std::fs::write(&left, b"x").unwrap();
    std::fs::write(
        folder.join(format!("{run}.csv")),
        format!("{run}-000000.mp4,0.000000,60.000000\n"),
    )
    .unwrap();
    let engine = Engine::start(Arc::clone(&store), None, options());
    std::thread::sleep(Duration::from_secs(14));
    engine.stop();
    let known = store.recordings(id, 0, now() + 60).unwrap().len();
    assert!(
        known > 0 || !left.exists(),
        "檔案還在硬碟上，但沒有登記：放不出來，也永遠不會被清掉"
    );
}

/// 一個收件網址沒反應，不能讓其他通知跟著等。
#[test]
fn one_dead_channel_does_not_hold_up_the_others() {
    let (_f, store) = open();
    let dead = TcpListener::bind("127.0.0.1:0").unwrap();
    let dead_at = dead.local_addr().unwrap();
    std::thread::spawn(move || {
        let mut kept = Vec::new(); // 接起來但不回答
        dead.incoming().for_each(|s| kept.push(s));
    });
    let good = TcpListener::bind("127.0.0.1:0").unwrap();
    let good_at = good.local_addr().unwrap();
    let heard = Arc::new(Mutex::new(Vec::new()));
    let ears = Arc::clone(&heard);
    std::thread::spawn(move || {
        for stream in good.incoming() {
            let mut stream = stream.unwrap();
            let mut data = [0; 65536];
            let size = stream.read(&mut data).unwrap();
            assert!(size > 0);
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
            ears.lock().unwrap().push(Instant::now());
        }
    });
    for (name, address) in [("壞的", dead_at), ("好的", good_at)] {
        let channel = Channel {
            name: name.into(),
            active: true,
            net: Net::Webhook {
                url: format!("http://{address}/"),
            },
            route: Route {
                severity: Severity::Low,
                sites: vec![],
                kinds: vec![],
                schedule: vec![],
                after_ai: false,
            },
            quiet: 0,
        };
        store.add_doc(&channel, 0).unwrap();
    }
    store.queue_notices(0, |_| Vec::new()).unwrap();
    for n in 0..4 {
        let draft = Draft {
            source_id: n.to_string(),
            kind: "FireDetection".into(),
            channel_id: "1".into(),
            channel_name: "鍋爐".into(),
            happened_at: now(),
            severity: Severity::High,
            task: None,
            detail: String::new(),
            image: Err("沒有".into()),
            areas: vec![],
        };
        store.save_event(store.own_device(), &draft, now()).unwrap();
    }
    let began = Instant::now();
    let engine = Engine::start(Arc::clone(&store), None, options());
    while heard.lock().unwrap().len() < 4 && began.elapsed() < Duration::from_secs(90) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let times: Vec<u64> = heard.lock().unwrap().iter().map(|t| (*t - began).as_secs()).collect();
    engine.stop();
    assert!(
        times.len() == 4 && times[3] < 15,
        "四筆明火警報送到好的那個，各花了 {times:?} 秒"
    );
}
