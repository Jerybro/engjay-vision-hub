#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "測試裡出錯就該停"
)]
//! 每一頁都用真的瀏覽器開一次：不能空白、不能有程式錯誤、不能出現沒處理好的內容。

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

const PAGES: [(&str, &str); 21] = [
    ("home", "最新警報"),
    ("wall", "即時影像"),
    ("events", "筆"),
    ("playback", "錄影回放"),
    ("map", "電子地圖"),
    ("find", "找影片"),
    ("report", "每天的警報數"),
    ("orders", "待處理"),
    ("tasks", "產線離崗"),
    ("datasets", "通過審核"),
    ("models", "還沒有模型"),
    ("places", "示範一廠"),
    ("notices", "最近的通知"),
    ("admin", "這台電腦"),
    ("admin?tab=devices", "看不懂的內容"),
    ("admin?tab=users", "帳號"),
    ("admin?tab=keys", "金鑰"),
    ("admin?tab=audit", "操作紀錄"),
    ("datasets?id=1", "類別"),
    ("events?id=1", "筆"),
    ("orders?id=1", "工單"),
];
/// 出現就是有東西沒處理好。
const BROKEN: [&str; 6] = ["[object ", ">undefined", "undefined<", "NaN", "Invalid Date", ">null<"];

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

fn browser() -> PathBuf {
    let known = [
        "/usr/bin/google-chrome",
        "/usr/bin/chromium",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "C:/Program Files/Google/Chrome/Application/chrome.exe",
        "C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe",
    ];
    std::env::var("HUB_BROWSER")
        .map(PathBuf::from)
        .ok()
        .or_else(|| known.iter().map(PathBuf::from).find(|p| p.exists()))
        .unwrap_or_else(|| panic!("找不到 Chrome 或 Edge，請用 HUB_BROWSER 指定"))
}

fn start(folder: &Path) -> (Running, String) {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut hub = Command::new(env!("CARGO_BIN_EXE_hub"));
    hub.arg("demo").current_dir(folder).stdout(Stdio::piped());
    for (name, _) in std::env::vars().filter(|(name, _)| name.starts_with("HUB_")) {
        hub.env_remove(name);
    }
    let mut child = Running(hub.env("HUB_PORT", port.to_string()).spawn().unwrap());
    let mut line = String::new();
    BufReader::new(child.0.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    assert!(line.contains("已啟動"), "{line}");
    (child, format!("http://127.0.0.1:{port}"))
}

/// 開一頁，回傳（畫好的內容, 瀏覽器印出的訊息）。
fn open(url: &str, profile: &Path) -> (String, String) {
    let done = Command::new(browser())
        .args(["--headless=new", "--disable-gpu", "--no-sandbox", "--no-first-run"])
        .args([
            "--enable-logging=stderr",
            "--virtual-time-budget=4000",
            "--timeout=15000",
            "--window-size=1440,900",
            "--dump-dom",
        ])
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg(url)
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (text(&done.stdout), text(&done.stderr))
}

fn problems(html: &str, log: &str, expected: &str) -> Vec<String> {
    let main = html.split("<main").nth(1).unwrap_or_default();
    let mut found: Vec<String> = BROKEN
        .iter()
        .filter(|b| main.contains(*b))
        .map(|b| format!("畫面出現 {b}"))
        .collect();
    if !main.contains(expected) {
        // 錯誤提示排在最後面，所以頭尾都留
        let all: Vec<char> = main.chars().collect();
        let part = |s: Option<&[char]>| s.unwrap_or(&all).iter().collect::<String>();
        let shown = part(all.get(..1500)) + "……" + &part(all.get(all.len().saturating_sub(600)..));
        found.push(format!("沒看到「{expected}」，畫面是：{shown}"));
    }
    found.extend(
        log.lines()
            .filter(|l| l.contains("CONSOLE") && l.contains("Uncaught"))
            .map(str::to_owned),
    );
    found
}

#[test]
fn every_page_opens_without_errors() {
    let folder = tempfile::tempdir().unwrap();
    let (_hub, address) = start(folder.path());
    let mut bad = Vec::new();
    for some in PAGES.chunks(5) {
        std::thread::scope(|scope| {
            let jobs: Vec<_> = some
                .iter()
                .map(|(page, expected)| {
                    let (url, profile) = (
                        format!("{address}/#{page}"),
                        folder.path().join(page.replace(['?', '='], "-")),
                    );
                    scope.spawn(move || {
                        let (html, log) = open(&url, &profile);
                        (page, problems(&html, &log, expected))
                    })
                })
                .collect();
            for job in jobs {
                let (page, found) = job.join().unwrap();
                bad.extend(found.into_iter().map(|p| format!("{page}：{p}")));
            }
        });
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn broken_pages_are_caught() {
    assert_eq!(problems("<main>待處理</main>", "", "待處理").len(), 0);
    assert_eq!(
        problems("<main>待處理[object HTMLButtonElement]</main>", "", "待處理").len(),
        1
    );
    assert_eq!(problems("<main></main>", "", "待處理").len(), 1);
    let log = "[1:CONSOLE:3] \"Uncaught TypeError: x\", source: app.js (3)";
    assert_eq!(problems("<main>待處理</main>", log, "待處理").len(), 1);
}
