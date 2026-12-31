//! 同時、很慢、很多的請求，以及刪除後留下的檔案。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::http::StatusCode;
use common::{As, camera, hub};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use tokio_stream::wrappers::ReceiverStream;

const OK: StatusCode = StatusCode::OK;

type Piece = Result<Bytes, std::io::Error>;

fn slow_body() -> (tokio::sync::mpsc::Sender<Piece>, Body) {
    let (send, receive) = tokio::sync::mpsc::channel(1);
    (send, Body::from_stream(ReceiverStream::new(receive)))
}

/// a.mp4 和 a.mkv 同時上傳，兩個都先寫 a.part。
#[tokio::test(flavor = "multi_thread")]
async fn two_uploads_at_once_do_not_mix() {
    let hub = hub("");
    let (one, first) = slow_body();
    let (two, second) = slow_body();
    let feed = async {
        for _ in 0..50 {
            one.send(Ok(Bytes::from_static(&[b'A'; 1000]))).await.ok();
            two.send(Ok(Bytes::from_static(&[b'B'; 1000]))).await.ok();
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        drop((one, two));
    };
    let (a, b, ()) = tokio::join!(
        hub.call("POST", "/api/videos/a.mp4", &[], first),
        hub.call("POST", "/api/videos/a.mkv", &[], second),
        feed
    );
    let read = |name: &str| std::fs::read(hub.folder.path().join("videos").join(name)).unwrap_or_default();
    let what = |data: &[u8]| {
        let count = |x: u8| data.iter().filter(|b| **b == x).count();
        (data.len(), count(b'A'), count(b'B'))
    };
    let (mp4, mkv) = (read("a.mp4"), read("a.mkv"));
    assert_eq!(
        (what(&mp4), what(&mkv)),
        ((50_000, 50_000, 0), (50_000, 0, 50_000)),
        "（長度, A, B）；回應 {} {}",
        a.0,
        b.0
    );
}

/// 上傳到一半斷線，半個檔要刪掉。
#[tokio::test(flavor = "multi_thread")]
async fn a_broken_upload_leaves_no_half_file() {
    let hub = hub("");
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = door.local_addr().unwrap();
    tokio::spawn(web::serve(door, Arc::clone(&hub.hub)));
    let mut wire = tokio::net::TcpStream::connect(address).await.unwrap();
    let head = "POST /api/videos/big.mp4 HTTP/1.1\r\nHost: localhost\r\nContent-Length: 100000000\r\n\r\n";
    wire.write_all(head.as_bytes()).await.unwrap();
    for _ in 0..50 {
        wire.write_all(&[7; 100_000]).await.unwrap();
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    drop(wire);
    tokio::time::sleep(Duration::from_secs(3)).await;
    let left: Vec<_> = std::fs::read_dir(hub.folder.path().join("videos"))
        .unwrap()
        .map(|f| f.unwrap())
        .map(|f| (f.file_name(), f.metadata().unwrap().len()))
        .collect();
    assert!(left.is_empty(), "留下 {left:?}");
}

/// 一台網路不好的裝置卡著四個上報，其他裝置的警報要等到它逾時。
#[tokio::test(flavor = "multi_thread")]
async fn one_slow_device_does_not_block_the_others() {
    let hub = Arc::new(hub(""));
    let store = store::Store::open(hub.folder.path(), chrono_tz::Asia::Taipei).unwrap();
    let bad = store.add_device("網路不好的", 0).unwrap();
    let mut stuck = Vec::new();
    for _ in 0..4 {
        let (send, body) = slow_body();
        send.send(Ok(Bytes::from_static(b"{"))).await.unwrap();
        let (hub, path) = (Arc::clone(&hub), format!("/ingest/{bad}"));
        stuck.push((
            send,
            tokio::spawn(async move { hub.call("POST", &path, &[], body).await.0 }),
        ));
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let asked = Instant::now();
    let good = tokio::time::timeout(Duration::from_secs(20), hub.alarm(1)).await;
    assert!(
        good.is_ok(),
        "另一台裝置的明火警報等了 {:?} 還沒被收下",
        asked.elapsed()
    );
}

/// 「同一個帳號一分鐘最多錯 10 次」：同時送就沒有這個限制。
#[tokio::test(flavor = "multi_thread")]
async fn guessing_in_parallel_is_limited_too() {
    let hub = Arc::new(hub("password1"));
    let mut tries = tokio::task::JoinSet::new();
    for n in 0..60 {
        let hub = Arc::clone(&hub);
        // 第 50 個才猜對
        let guess = if n == 50 {
            "password1".to_owned()
        } else {
            format!("wrong{n:03}")
        };
        tries.spawn(async move {
            (
                n,
                hub.post("/login", json!({"name": "admin", "password": guess})).await.0,
            )
        });
    }
    let all = tries.join_all().await;
    let right = all.iter().find(|(n, _)| *n == 50).unwrap().1;
    let wrong = all.iter().filter(|(_, s)| *s == StatusCode::UNAUTHORIZED).count();
    assert_ne!(
        right, OK,
        "一口氣猜 60 次，第 51 個猜中就登入了（另外 {wrong} 次回密碼不對）"
    );
}

/// 這個程式用過的最高記憶體，MB。同一個檔的其他測試也會用到，所以這個測試要單獨跑。
fn peak() -> u64 {
    let ask = format!("(Get-Process -Id {}).PeakWorkingSet64", std::process::id());
    let out = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command", &ask])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse::<u64>().unwrap() >> 20
}

/// 沒登入的人同時送一批登入，每個都佔 19 MB。
#[tokio::test(flavor = "multi_thread")]
async fn a_burst_of_logins_does_not_eat_the_memory() {
    let hub = Arc::new(hub("password1"));
    let before = peak();
    let mut tries = tokio::task::JoinSet::new();
    for n in 0..500 {
        let hub = Arc::clone(&hub);
        tries.spawn(async move {
            hub.post("/login", json!({"name": format!("x{n}"), "password": "x"}))
                .await
                .0
        });
    }
    tries.join_all().await;
    let after = peak();
    assert!(after < before + 1000, "登入前 {before} MB，最高 {after} MB");
}

fn film(path: &std::path::Path, seconds: &str) {
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x240:rate=10",
            "-t",
            seconds,
        ])
        .args(["-c:v", "libx264", "-g", "10"])
        .arg(path)
        .status()
        .unwrap();
    assert!(made.success());
}

fn length(path: &std::path::Path) -> f64 {
    let out = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse().unwrap_or(-1.0)
}

/// 同一秒剪同一台、同一個開頭的兩段（按兩下、或兩個人），檔名一樣。
#[tokio::test(flavor = "multi_thread")]
async fn two_clips_from_the_same_moment_are_both_kept() {
    let hub = hub("");
    let me = As(&hub, String::new());
    let site = me.add("sites", json!({"name": "一廠"})).await;
    let id = me.add("cameras", camera("大門", site)).await;
    let store = store::Store::open(hub.folder.path(), chrono_tz::Asia::Taipei).unwrap();
    std::fs::create_dir_all(store.recording_file(&id.to_string())).unwrap();
    let file = format!("{id}/a.mp4");
    film(&store.recording_file(&file), "60");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let start = now - 120;
    store.add_recording(id, start, start + 60, &file, 1).unwrap();
    let cut = |name: &str, long: i64| json!({"name": name, "camera": id, "from": start, "to": start + long});
    let (a, b) = tokio::join!(
        me.post("/api/clips", cut("短", 10)),
        me.post("/api/clips", cut("長", 50))
    );
    let mut got = Vec::new();
    for (what, reply) in [("短", &a), ("長", &b)] {
        let kept = reply.1["id"]
            .as_i64()
            .map(|c| store.doc::<model::Clip>(c).unwrap().body.file);
        let long = kept.map_or(-1.0, |f| length(&hub.folder.path().join("clips").join(f)).round());
        got.push((what, reply.0.as_u16(), long));
    }
    assert_eq!(
        got,
        [("短", 200, 10.0), ("長", 200, 50.0)],
        "（名稱, 狀態, 秒數）{} {}",
        a.1,
        b.1
    );
}

/// 刪掉片段、模型之後，檔案要跟著走。
#[tokio::test]
async fn deleting_a_clip_or_model_deletes_the_file() {
    let hub = hub("");
    let me = As(&hub, String::new());
    let site = me.add("sites", json!({"name": "一廠"})).await;
    let camera = me.add("cameras", camera("大門", site)).await;
    let store = store::Store::open(hub.folder.path(), chrono_tz::Asia::Taipei).unwrap();
    let clip = json!({"name": "片段", "camera": camera, "start": 0, "end": 10, "file": "1-0-1.mp4", "who": "甲"});
    let clip = store
        .add_doc(&serde_json::from_value::<model::Clip>(clip).unwrap(), 0)
        .unwrap();
    let trained = json!({"name": "模型", "file": "m.onnx", "classes": ["person"]});
    let trained = store
        .add_doc(&serde_json::from_value::<model::Trained>(trained).unwrap(), 0)
        .unwrap();
    let files = [
        hub.folder.path().join("clips/1-0-1.mp4"),
        hub.folder.path().join("models/m.onnx"),
    ];
    for file in &files {
        std::fs::write(file, b"x").unwrap();
    }
    assert_eq!(me.delete(&format!("/api/docs/clips/{clip}")).await.0, OK);
    assert_eq!(me.delete(&format!("/api/docs/models/{trained}")).await.0, OK);
    let left: Vec<_> = files
        .iter()
        .filter(|f| f.exists())
        .map(|f| f.file_name().unwrap())
        .collect();
    assert!(left.is_empty(), "刪掉之後還在：{left:?}");
}

/// 有人正在下載資料集，另一個人也按匯出，前一個人拿到壞檔。
#[tokio::test(flavor = "multi_thread")]
async fn exporting_twice_does_not_break_the_first_download() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt};
    let hub = hub("");
    let me = As(&hub, String::new());
    let set = me.add("datasets", json!({"name": "集", "classes": ["person"]})).await;
    let store = store::Store::open(hub.folder.path(), chrono_tz::Asia::Taipei).unwrap();
    let mut seed = 1_u32;
    let mut add = || {
        // 雜訊壓不小，一張大約 3 MB
        let noise = image::RgbImage::from_fn(1000, 1000, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = (seed >> 7).to_le_bytes();
            image::Rgb([a, b, c])
        });
        let mut out = std::io::Cursor::new(Vec::new());
        noise.write_to(&mut out, image::ImageFormat::Png).unwrap();
        store
            .add_sample(
                set,
                &store::NewSample {
                    data: &out.into_inner(),
                    size: (1000, 1000),
                    quality: "",
                    boxes: &[],
                },
                "甲",
                0,
            )
            .unwrap();
        let new = store::Wanted {
            state: "new".into(),
            ..store::Wanted::default()
        };
        for s in store.samples(set, &new, 0, 100).unwrap() {
            store.label_sample(s.id, "new", "approved", &[], "甲", 0).unwrap();
        }
    };
    (0..8).for_each(|_| add());
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = door.local_addr().unwrap();
    tokio::spawn(web::serve(door, Arc::clone(&hub.hub)));
    let path = format!("/api/datasets/{set}/export.zip");
    let wire = tokio::net::TcpStream::connect(address).await.unwrap();
    let mut first = tokio::io::BufReader::new(wire);
    let ask = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    first.write_all(ask.as_bytes()).await.unwrap();
    let mut length = 0;
    loop {
        let mut line = String::new();
        first.read_line(&mut line).await.unwrap();
        if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
            length = n.trim().parse::<usize>().unwrap();
        }
        if line == "\r\n" {
            break;
        }
    }
    // 第一個人網路慢，還在收；第二個人這時候也匯出
    tokio::time::sleep(Duration::from_millis(300)).await;
    add();
    assert_eq!(hub.call("GET", &path, &[], Body::empty()).await.0, OK);
    let mut bytes = Vec::new();
    first.read_to_end(&mut bytes).await.ok();
    let opened = zip::ZipArchive::new(std::io::Cursor::new(bytes.clone())).map(|z| z.len());
    assert!(
        opened.is_ok() && bytes.len() == length,
        "應該收到 {length} 位元組，收到 {}；打開：{opened:?}",
        bytes.len()
    );
}

/// 帳號停用之後，已經開著的即時畫面還一直送。
#[tokio::test(flavor = "multi_thread")]
async fn a_disabled_account_stops_seeing_live_pictures() {
    use axum::http::Request;
    use tokio_stream::StreamExt;
    use tower::ServiceExt;
    let hub = hub("password1");
    let admin = hub.login("admin", "password1").await;
    let site = admin.add("sites", json!({"name": "一廠"})).await;
    let mut body = camera("大門", site);
    body["url"] = json!("demo:1");
    let id = admin.add("cameras", body).await;
    let new = json!({"name": "警衛", "password": "password2", "role": "viewer", "sites": []});
    let user = admin.post("/api/users", new).await.1["id"].clone();
    let guard = hub.login("警衛", "password2").await;
    let request = Request::get(format!("/api/live?cameras={id}"))
        .header("host", "localhost")
        .header("cookie", &guard.1)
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
    while live.next().await.unwrap().unwrap().len() <= 8 {}
    let off = json!({"role": "viewer", "sites": [], "active": false});
    assert_eq!(admin.put(&format!("/api/users/{user}"), off).await.0, OK);
    assert_eq!(guard.get("/api/events").await.0, StatusCode::UNAUTHORIZED);
    let began = Instant::now();
    let mut late = 0; // 停用 10 秒之後還收到幾張
    while began.elapsed() < Duration::from_secs(15) {
        match tokio::time::timeout(Duration::from_secs(2), live.next()).await {
            Ok(Some(Ok(part))) => late += usize::from(part.len() > 8 && began.elapsed() > Duration::from_secs(10)),
            Ok(_) => break,
            Err(_) => {}
        }
    }
    assert_eq!(late, 0, "停用 10 秒後還收到幾張即時畫面");
}
