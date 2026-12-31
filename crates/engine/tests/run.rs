//! 整條線：真的 ffmpeg 畫面 → 看圖步驟（假的模型服務）→ 警報 → 通知送到假的收件網址。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use brain::{Brain, Settings};
use engine::{Engine, Options};
use model::docs::{Channel, Net, Route};
use model::task::{Entry, Key, KeyKind, Step, Test};
use model::{Camera, Severity, Site, Task, Verdict};
use serde_json::{Value, json};
use store::{Filter, SceneFilter, Store};

type Heard = Arc<Mutex<Vec<(String, Value)>>>;

fn answer(stream: TcpStream, heard: &Heard) {
    let mut reader = BufReader::new(stream);
    let (mut first, mut length) = (String::new(), 0);
    reader.read_line(&mut first).unwrap();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
        if line == "\r\n" || line.is_empty() {
            break;
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).unwrap();
    let body: Value = serde_json::from_slice(&body).unwrap();
    let path = first.split(' ').nth(1).unwrap().to_owned();
    let asked = body.to_string();
    let said = if asked.contains("有沒有積水") {
        r#"{"有積水": true, "說明": "地上有水"}"#
    } else {
        "走道上沒有人"
    };
    let reply = json!({"choices": [{"message": {"content": said}}]}).to_string();
    heard.lock().unwrap().push((path, body));
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reply.len()
    );
    reader.get_mut().write_all((head + &reply).as_bytes()).unwrap();
}

fn until(what: &str, ready: impl Fn() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(started.elapsed() < Duration::from_secs(25), "等不到：{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn from_picture_to_notice() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let heard = Heard::default();
    let ears = Arc::clone(&heard);
    std::thread::spawn(move || listener.incoming().for_each(|s| answer(s.unwrap(), &ears)));

    let folder = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(folder.path(), chrono_tz::Asia::Taipei).unwrap());
    let site = store
        .add_doc(
            &Site {
                name: "一廠".into(),
                note: String::new(),
                plan: None,
            },
            0,
        )
        .unwrap();
    let camera: Camera =
        serde_json::from_value(json!({"name": "走道", "site": site, "url": "demo:1", "active": true, "describe": 5}))
            .unwrap();
    let camera = store.add_doc(&camera, 0).unwrap();
    let task = |name: &str, yes: bool| Task {
        name: name.into(),
        camera,
        active: true,
        kind: name.into(),
        severity: Severity::High,
        entry: Entry::Every { seconds: 5 },
        steps: vec![Step {
            question: "地上有沒有積水？".into(),
            keys: vec![Key {
                name: "有積水".into(),
                kind: KeyKind::YesNo,
            }],
            pass: Test::Is {
                key: "有積水".into(),
                yes,
            },
            wait: 0,
        }],
        schedule: vec![],
        cooldown: 3600,
        blur: false,
    };
    let wet = store.add_doc(&task("積水", true), 0).unwrap();
    store.add_doc(&task("地板乾的", false), 0).unwrap(); // 條件不成立，不能發
    let channel = |name: &str, severity, after_ai| Channel {
        name: name.into(),
        active: true,
        net: Net::Webhook {
            url: format!("{address}/{name}"),
        },
        route: Route {
            severity,
            sites: vec![],
            kinds: vec![],
            schedule: vec![],
            after_ai,
        },
        quiet: 0,
    };
    store.add_doc(&channel("now", Severity::High, false), 0).unwrap();
    store.add_doc(&channel("checked", Severity::High, true), 0).unwrap();
    store.queue_notices(0, |_| Vec::new()).unwrap(); // 記住從哪裡開始

    let brain = Brain::new(Settings {
        url: format!("{address}/v1"),
        model: "m".into(),
        key: String::new(),
        embed_model: None,
    });
    let options = Options {
        ffmpeg: "ffmpeg".into(),
        public_url: "http://hub".into(),
    };
    let engine = Engine::start(Arc::clone(&store), Some(Arc::new(brain)), options);
    let heard_at = |path: &str| {
        heard
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| p == path)
            .cloned()
            .collect::<Vec<_>>()
    };

    until("通知", || !heard_at("/now").is_empty());
    let events = store.events(&Filter::default(), 10, None).unwrap();
    assert_eq!(events.len(), 1, "{events:?}");
    let e = &events[0];
    assert_eq!(
        (e.task, e.camera, e.severity, e.detail.as_str()),
        (Some(wet), Some(camera), Severity::High, "有積水：是、說明：地上有水")
    );
    assert!(
        std::fs::read(store.image_path(e.id).unwrap())
            .unwrap()
            .starts_with(b"\xff\xd8")
    );
    assert_eq!(heard_at("/now")[0].1["link"], format!("http://hub/#events?id={}", e.id));
    let filter = SceneFilter {
        cameras: vec![camera],
        start: None,
        end: None,
        words: vec![],
    };
    until("畫面描述", || !store.scenes(&filter, 1).unwrap().is_empty());
    assert_eq!(store.scenes(&filter, 1).unwrap()[0].caption, "走道上沒有人");

    // 要等 AI 的那個：AI 不同意就不送
    assert!(heard_at("/checked").is_empty());
    store.set_verdict(e.id, Verdict::Rejected, "是反光", "", "m").unwrap();
    until("略過", || {
        store.notices(10).unwrap().iter().any(|n| n.state == "skipped")
    });
    assert!(heard_at("/checked").is_empty());

    // 停用攝影機，影像就跟著停
    store
        .change_doc::<Camera>(camera, 1, |c| {
            c.active = false;
            Ok(())
        })
        .unwrap();
    until("攝影機停下", || engine.health().is_empty());
    engine.stop();
    assert!(engine.problems().is_empty(), "{:?}", engine.problems());
}
