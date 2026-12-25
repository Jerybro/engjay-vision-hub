#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

use brain::{Brain, Settings};
use chrono_tz::Asia::Taipei;
use model::{Draft, Status, Verdict};
use serde_json::{Value, json};
use store::Store;
use verify::{Later, read_answer, step};

fn open() -> (tempfile::TempDir, Store) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), Taipei).unwrap();
    let token = store.add_device("d", 0).unwrap();
    let device = store.device_by_token(&token).unwrap().unwrap();
    let draft = Draft {
        source_id: "a".into(),
        kind: "FireDetection".into(),
        channel_id: "1".into(),
        channel_name: "鍋爐區".into(),
        happened_at: 0,
        severity: model::Severity::High,
        task: None,
        detail: String::new(),
        image: Ok(b"\xff\xd8\xff picture".to_vec()),
        areas: vec![],
    };
    store.save_event(device, &draft, 0).unwrap();
    (folder, store)
}

fn talk(url: &str, model: &str, key: &str) -> Brain {
    Brain::new(Settings {
        url: url.into(),
        model: model.into(),
        key: key.into(),
        embed_model: None,
    })
}

/// 真的開一個 HTTP 服務，回一次答案，並把收到的請求傳回來。
fn server(status: &'static str, body: String) -> (String, std::thread::JoinHandle<(String, Value)>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);
        let (mut head, mut length) = (String::new(), 0);
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().unwrap();
            }
            if line == "\r\n" {
                break;
            }
            head += &line;
        }
        let mut sent = vec![0; length];
        reader.read_exact(&mut sent).unwrap();
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        reader.get_mut().write_all(reply.as_bytes()).unwrap();
        (head, serde_json::from_slice(&sent).unwrap())
    });
    (url, thread)
}

fn says(content: &str) -> String {
    json!({"choices": [{"message": {"content": content}}]}).to_string()
}

#[test]
fn a_real_round_trip_saves_the_opinion_but_not_the_status() {
    let (_f, store) = open();
    let (url, seen) = server(
        "200 OK",
        says(r#"<think>想</think>{"answer":"no","reason":"是燈光反射","caption":"鍋爐旁有反光"}"#),
    );
    assert_eq!(
        step(&store, &talk(&url, "看圖模型", "secret"), &mut Later::default()).unwrap(),
        (true, String::new())
    );
    let (head, sent) = seen.join().unwrap();
    assert!(head.starts_with("POST /v1/chat/completions") && head.to_lowercase().contains("bearer secret"));
    assert!(
        sent["messages"][0]["content"][0]["image_url"]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg;base64,/9j/")
    );
    assert!(
        sent["messages"][0]["content"][1]["text"]
            .as_str()
            .unwrap()
            .contains("明火")
    );
    let e = store.event(1).unwrap();
    assert_eq!(
        (e.verdict, e.status, e.caption.as_str()),
        (Verdict::Rejected, Status::Open, "鍋爐旁有反光")
    );
}

#[test]
fn offline_waits_but_refusal_is_recorded() {
    let (_f, store) = open();
    let (busy, _t) = server("503 Busy", String::new());
    let (worked, problem) = step(&store, &talk(&busy, "m", ""), &mut Later::default()).unwrap();
    assert!(!worked && !problem.is_empty());
    assert_eq!(store.event(1).unwrap().verdict, Verdict::None);
    let (refused, _t) = server("401 No", String::new());
    assert!(step(&store, &talk(&refused, "m", ""), &mut Later::default()).unwrap().0);
    assert_eq!(store.event(1).unwrap().verdict, Verdict::Failed);
}

#[test]
fn only_the_agreed_format_counts() {
    let good = r#"{"answer":"yes","reason":"r","caption":"c"}"#;
    for text in [good.to_owned(), format!("```json\n{good}\n```")] {
        assert_eq!(read_answer(&text).unwrap().verdict, Verdict::Supported, "{text}");
    }
    for text in [
        "",
        "yes",
        "[]",
        r#"{"answer":"maybe"}"#,
        r#"{"answer":true}"#,
        r#"我覺得 {"answer":"yes"}"#,
    ] {
        assert!(read_answer(text).is_err(), "{text}");
    }
}

#[test]
fn missing_file_is_a_failure_not_a_loop() {
    let (folder, store) = open();
    std::fs::remove_dir_all(folder.path().join("images")).unwrap();
    assert!(
        step(&store, &talk("http://127.0.0.1:9", "m", ""), &mut Later::default())
            .unwrap()
            .0
    );
    assert_eq!(store.event(1).unwrap().verdict, Verdict::Failed);
}
