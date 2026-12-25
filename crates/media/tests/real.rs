//! 用真的 ffmpeg 跑，所以電腦上要裝好；沒裝就是不通過，不略過。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use std::path::Path;
use std::time::{Duration, Instant};

use media::{Error, Feed, Piece, Plan, Source, export, snapshot};

fn ffmpeg() -> &'static Path {
    Path::new("ffmpeg")
}

fn until(what: &str, limit: u64, mut ready: impl FnMut() -> bool) {
    let start = Instant::now();
    while !ready() {
        assert!(start.elapsed() < Duration::from_secs(limit), "等太久：{what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn live_frames_recording_and_clip_from_one_source() {
    let folder = tempfile::tempdir().unwrap();
    let plan = Plan {
        ffmpeg: ffmpeg().into(),
        source: Source::Pattern(1),
        fps: 5,
        record: Some(folder.path().into()),
    };
    let feed = Feed::start(plan);
    let frames = feed.frames();
    until("第一張畫面", 20, || frames.borrow().is_some());
    let first = frames.borrow().clone().unwrap();
    assert!(first.jpeg.starts_with(b"\xff\xd8\xff") && first.jpeg.ends_with(b"\xff\xd9"));
    until("後面的畫面", 5, || {
        frames.borrow().as_ref().is_some_and(|f| f.at >= first.at + 3000)
    });
    assert!(feed.health().up);
    let saved = feed.stop();
    assert_eq!(saved.len(), 1, "停下時最後一段也要存好");
    let part = &saved[0];
    assert!(
        (2..=8).contains(&(part.end - part.start)) && part.bytes > 10_000,
        "{part:?}"
    );
    assert!((part.end - first.at / 1000).abs() <= 8, "時間要對得上實際時間");
    let target = folder.path().join("clip.mp4");
    let piece = Piece {
        file: folder.path().join(&part.file),
        start: part.start,
        end: part.end,
    };
    export(ffmpeg(), &[piece], part.start + 1, part.end, &target).unwrap();
    assert!(std::fs::read(&target).unwrap().get(4..8) == Some(b"ftyp"));
    let left: Vec<_> = std::fs::read_dir(folder.path())
        .unwrap()
        .map(|f| f.unwrap().file_name())
        .collect();
    assert_eq!(left.len(), 2, "不留清單和暫存檔：{left:?}");
}

#[test]
fn a_dead_camera_says_why_and_stops_quickly() {
    // 接了就掛斷的假攝影機
    let door = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let gone = Source::Rtsp(format!("rtsp://admin:s3cret@{}/live", door.local_addr().unwrap()));
    std::thread::spawn(move || door.incoming().for_each(drop));
    let failed = snapshot(ffmpeg(), &gone).unwrap_err().to_string();
    assert!(!failed.contains("s3cret"), "{failed}");
    let feed = Feed::start(Plan {
        ffmpeg: ffmpeg().into(),
        source: gone,
        fps: 5,
        record: None,
    });
    until("斷線原因", 20, || feed.health().problem.contains("失敗"));
    let health = feed.health();
    assert!(!health.up && !health.problem.contains("s3cret"), "{health:?}");
    let asked = Instant::now();
    feed.stop();
    assert!(asked.elapsed() < Duration::from_secs(3));
}

#[test]
fn missing_ffmpeg_is_named() {
    assert!(matches!(
        snapshot(Path::new("no-such-ffmpeg"), &Source::Pattern(1)),
        Err(Error::NoFfmpeg(_))
    ));
}
