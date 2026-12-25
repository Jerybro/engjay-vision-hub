//! 看圖任務排隊：等待不擋別人、停用和關閉都不會誤發。要有 ffmpeg。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use brain::{Brain, Settings};
use engine::{Engine, Options};
use model::task::{Entry, Key, KeyKind, Step, Test};
use model::{Camera, Severity, Site, Task};
use serde_json::{Value, json};
use store::{Filter, Store};

struct Place {
    folder: tempfile::TempDir,
    store: Arc<Store>,
    engine: Arc<Engine>,
    camera: i64,
    /// 模型服務收到的問題
    asked: Arc<Mutex<Vec<String>>>,
    /// 模型服務每次等幾毫秒才回
    slow: Arc<AtomicU64>,
}

fn reply(stream: TcpStream, asked: &Mutex<Vec<String>>, slow: &AtomicU64) {
    let mut reader = BufReader::new(stream);
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).is_err() || line == "\r\n" || line.is_empty() {
            break;
        }
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() || body.is_empty() {
        return;
    }
    let body: Value = serde_json::from_slice(&body).unwrap();
    asked.lock().unwrap().push(
        body["messages"][0]["content"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c["text"].as_str())
            .collect(),
    );
    std::thread::sleep(Duration::from_millis(slow.load(Ordering::Relaxed)));
    let body = json!({"choices": [{"message": {"content": r#"{"成立": true}"#}}]}).to_string();
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    reader.get_mut().write_all((head + &body).as_bytes()).ok();
}

fn open() -> Place {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (asked, slow) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicU64::new(0)));
    let (ears, delay) = (Arc::clone(&asked), Arc::clone(&slow));
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (ears, delay) = (Arc::clone(&ears), Arc::clone(&delay));
            std::thread::spawn(move || reply(stream.unwrap(), &ears, &delay));
        }
    });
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
        serde_json::from_value(json!({"name": "走道", "site": site, "url": "demo:1", "active": true, "keep_days": 1}))
            .unwrap();
    let camera = store.add_doc(&camera, 0).unwrap();
    let brain = Brain::new(Settings {
        url,
        model: "m".into(),
        key: String::new(),
        embed_model: None,
    });
    let options = Options {
        ffmpeg: "ffmpeg".into(),
        public_url: String::new(),
    };
    let engine = Engine::start(Arc::clone(&store), Some(Arc::new(brain)), options);
    let place = Place {
        folder,
        store,
        engine,
        camera,
        asked,
        slow,
    };
    until("畫面", 25, || place.engine.latest(place.camera).is_some());
    place
}

fn until(what: &str, seconds: u64, ready: impl Fn() -> bool) {
    let started = Instant::now();
    while !ready() {
        assert!(
            started.elapsed() < Duration::from_secs(seconds),
            "{seconds} 秒內等不到：{what}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

impl Place {
    /// 每 5 秒看一次的任務；waits 是每一步之後等幾秒。
    fn task(&self, name: &str, waits: &[u32]) -> i64 {
        let step = |wait: &u32| Step {
            question: format!("{name}？"),
            keys: vec![Key {
                name: "成立".into(),
                kind: KeyKind::YesNo,
            }],
            pass: Test::Is {
                key: "成立".into(),
                yes: true,
            },
            wait: *wait as _,
        };
        let task = Task {
            name: name.into(),
            camera: self.camera,
            active: true,
            kind: name.into(),
            severity: Severity::High,
            entry: Entry::Every { seconds: 5 },
            steps: waits.iter().map(step).collect(),
            schedule: vec![],
            cooldown: 3600,
            blur: false,
        };
        self.store.add_doc(&task, 0).unwrap()
    }
    fn asked(&self, name: &str) -> usize {
        self.asked.lock().unwrap().iter().filter(|q| q.contains(name)).count()
    }
    fn alarms(&self, name: &str) -> usize {
        self.store
            .events(&Filter::default(), 100, None)
            .unwrap()
            .iter()
            .filter(|e| e.kind == name)
            .count()
    }
}

#[test]
fn a_task_that_waits_does_not_hold_the_others() {
    let p = open();
    p.task("慢任務", &[25, 0]);
    until("慢任務問第一步", 15, || p.asked("慢任務") == 1);
    p.task("火災", &[0]);
    until(
        "另一個任務的警報（慢任務第一步之後要等 25 秒）",
        15,
        || p.alarms("火災") > 0,
    );
}

#[test]
fn a_task_switched_off_while_waiting_does_not_fire() {
    let p = open();
    let id = p.task("已停用", &[5, 0]);
    until("問第一步", 15, || p.asked("已停用") == 1);
    p.store
        .change_doc::<Task>(id, 1, |t| {
            t.active = false;
            Ok(())
        })
        .unwrap();
    std::thread::sleep(Duration::from_secs(9));
    assert_eq!(p.alarms("已停用"), 0, "任務停用之後還是發了警報");
}

#[test]
fn stopping_does_not_skip_the_wait_and_fire() {
    let p = open();
    p.task("確認十分鐘後還在", &[600, 0]);
    until("問第一步", 15, || p.asked("確認十分鐘後還在") == 1);
    std::thread::sleep(Duration::from_millis(500));
    p.engine.stop();
    assert_eq!(
        p.alarms("確認十分鐘後還在"),
        0,
        "關閉平台時，沒等到 600 秒就問第二步並發了警報"
    );
}

#[test]
fn stopping_does_not_wait_for_the_model() {
    let p = open();
    p.slow.store(40_000, Ordering::Relaxed);
    p.task("模型很慢", &[0]);
    until("問第一步", 15, || p.asked("模型很慢") == 1);
    let started = Instant::now();
    p.engine.stop();
    let took = started.elapsed().as_secs();
    assert!(took < 15, "模型 40 秒才回，關閉就等了 {took} 秒");
}

#[test]
fn recordings_of_a_deleted_camera_are_cleaned_up() {
    let p = open();
    let gone = p.camera + 100; // 這台攝影機已經刪掉了
    for (camera, name) in [(p.camera, "還在.mp4"), (gone, "刪掉的.mp4")] {
        std::fs::write(p.folder.path().join("recordings").join(name), b"x").unwrap();
        p.store.add_recording(camera, 1000, 1060, name, 1).unwrap();
    }
    until("現存攝影機的舊錄影被清掉", 20, || {
        p.store.recordings(p.camera, 0, 2000).unwrap().is_empty()
    });
    std::thread::sleep(Duration::from_secs(12)); // 再多整理兩輪
    assert_eq!(
        p.store.recordings(gone, 0, 2000).unwrap().len(),
        0,
        "1970 年的錄影，攝影機刪了就一直留著"
    );
}
