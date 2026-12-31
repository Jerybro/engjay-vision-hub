//! 一筆讓模型服務回 500 的影像，不能擋住其他警報的複核。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;

use brain::{Brain, Settings};
use model::{Draft, Severity, Verdict};
use serde_json::json;
use store::Store;

#[test]
fn one_bad_picture_does_not_block_the_rest() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    // 「壞」的警報一律 500（llama.cpp 解不開影像就是這樣回），其他正常回答
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let mut length = 0;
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
            let mut sent = vec![0; length];
            reader.read_exact(&mut sent).unwrap();
            let bad = String::from_utf8_lossy(&sent).contains("壞畫面");
            let body = json!({"choices": [{"message": {"content": r#"{"answer":"yes","reason":"r","caption":"c"}"#}}]})
                .to_string();
            let status = if bad { "500 Internal Server Error" } else { "200 OK" };
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            reader.get_mut().write_all(reply.as_bytes()).unwrap();
        }
    });
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), chrono_tz::Asia::Taipei).unwrap();
    for (i, place) in ["大門", "倉庫", "壞畫面"].iter().enumerate() {
        let draft = Draft {
            source_id: i.to_string(),
            kind: "FireDetection".into(),
            channel_id: "1".into(),
            channel_name: (*place).into(),
            happened_at: 0,
            severity: Severity::High,
            task: None,
            detail: String::new(),
            image: Ok(format!("\u{fffd}{i}").into_bytes()),
            areas: vec![],
        };
        store.save_event(store.own_device(), &draft, 0).unwrap();
    }
    let brain = Brain::new(Settings {
        url,
        model: "m".into(),
        key: String::new(),
        embed_model: None,
    });
    let mut later = verify::Later::default();
    for _ in 0..50 {
        verify::step(&store, &brain, &mut later).unwrap();
    }
    let done = [1, 2].map(|id| store.event(id).unwrap().verdict);
    assert_eq!(done, [Verdict::Supported; 2], "試了 50 輪，前面兩筆好的還沒輪到");
}
