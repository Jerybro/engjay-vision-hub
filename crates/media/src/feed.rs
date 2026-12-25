//! 一台攝影機一個 ffmpeg：同時送出即時畫面和存錄影。斷了自己重連。

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::sync::watch;

use crate::segments::Segments;
use crate::source::{command, wait};
use crate::{Error, Segment, Source};

/// 這麼久沒有新畫面就當作卡住，重開
const STALLED: Duration = Duration::from_secs(20);
const LONGEST_WAIT: Duration = Duration::from_secs(30);
const MAX_FRAME: usize = 8 * 1024 * 1024;

#[derive(Debug)]
pub struct Frame {
    /// 收到的時間，毫秒
    pub at: i64,
    pub jpeg: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub ffmpeg: PathBuf,
    pub source: Source,
    pub fps: u32,
    /// 錄影存到哪個資料夾；None 不錄
    pub record: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Health {
    pub up: bool,
    /// 什麼時候開始是現在這個狀態，秒
    pub since: i64,
    pub problem: String,
}

struct Shared {
    stop: AtomicBool,
    health: Mutex<Health>,
    child: Mutex<Option<Child>>,
    last: Mutex<Instant>,
    segments: Mutex<Vec<Segment>>,
}

pub struct Feed {
    pub plan: Plan,
    shared: Arc<Shared>,
    frames: watch::Receiver<Option<Arc<Frame>>>,
    thread: Option<JoinHandle<()>>,
}

fn millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    fn set(&self, up: bool, problem: &str) {
        let mut health = lock(&self.health);
        if health.up != up || health.since == 0 {
            (health.up, health.since) = (up, millis() / 1000);
        }
        if up || !problem.is_empty() {
            health.problem = problem.to_owned();
        }
    }
}

impl Feed {
    pub fn start(plan: Plan) -> Self {
        let (send, frames) = watch::channel(None);
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            health: Mutex::default(),
            child: Mutex::new(None),
            last: Mutex::new(Instant::now()),
            segments: Mutex::default(),
        });
        shared.set(false, "正在連線");
        let (work, job) = (Arc::clone(&shared), plan.clone());
        let thread = std::thread::spawn(move || run(&job, &work, &send));
        Self {
            plan,
            shared,
            frames,
            thread: Some(thread),
        }
    }

    pub fn frames(&self) -> watch::Receiver<Option<Arc<Frame>>> {
        self.frames.clone()
    }

    pub fn health(&self) -> Health {
        lock(&self.shared.health).clone()
    }

    /// 存好的錄影，拿走就不會再給。
    pub fn take_segments(&self) -> Vec<Segment> {
        std::mem::take(&mut lock(&self.shared.segments))
    }

    /// 固定呼叫：畫面卡住就把 ffmpeg 停掉，讓它重連。
    pub fn watch_over(&self) {
        if lock(&self.shared.last).elapsed() > STALLED {
            *lock(&self.shared.last) = Instant::now();
            if let Some(child) = lock(&self.shared.child).as_mut() {
                child.kill().ok(); // 剛好自己結束了也沒關係
            }
        }
    }

    /// 請 ffmpeg 好好收尾，最後一段錄影才讀得出來。回傳還沒登記的錄影。
    pub fn stop(mut self) -> Vec<Segment> {
        self.finish();
        self.take_segments()
    }

    fn finish(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        let live = self.health().up;
        if let Some(child) = lock(&self.shared.child).as_mut() {
            match child.stdin.as_mut() {
                // 剛好自己結束的話，寫不進去或停不掉都沒關係
                Some(pipe) if live => pipe.write_all(b"q").and_then(|()| pipe.flush()).ok(),
                _ => child.kill().ok(), // 還沒連上，沒有東西要收尾
            };
        }
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.finish();
    }
}

fn run(plan: &Plan, shared: &Shared, send: &watch::Sender<Option<Arc<Frame>>>) {
    let mut pause = Duration::from_secs(1);
    while !shared.stop.load(Ordering::Relaxed) {
        let started = Instant::now();
        *lock(&shared.last) = started;
        let ended = once(plan, shared, send);
        send.send_replace(None);
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        shared.set(
            false,
            &ended.err().map_or_else(|| "影像中斷".to_owned(), |e| e.to_string()),
        );
        pause = if started.elapsed() > LONGEST_WAIT {
            Duration::from_secs(1)
        } else {
            (pause * 2).min(LONGEST_WAIT)
        };
        let until = Instant::now() + pause;
        while Instant::now() < until && !shared.stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// 從開到斷一次。
fn once(plan: &Plan, shared: &Shared, send: &watch::Sender<Option<Arc<Frame>>>) -> Result<(), Error> {
    let run = millis();
    let mut segments = None;
    let mut order = command(&plan.ffmpeg);
    order.args(plan.source.input());
    if let Some(folder) = &plan.record {
        std::fs::create_dir_all(folder)?;
        let list = Segments::new(folder, run);
        order
            .args(["-map", "0:v:0", "-map", "0:a:0?"])
            .args(plan.source.recording_codec())
            .args(["-c:a", "aac"])
            .args(list.arguments(run));
        segments = Some(list);
    }
    let filter = format!("fps={},scale='min(1280,iw)':-2", plan.fps);
    order.args([
        "-map", "0:v:0", "-an", "-vf", &filter, "-c:v", "mjpeg", "-q:v", "5", "-pix_fmt", "yuvj420p", "-f", "mpjpeg",
        "pipe:1",
    ]);
    let mut child = order
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(Error::NoFfmpeg)?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    *lock(&shared.child) = Some(child);
    let last_words = std::thread::spawn(move || {
        let lines = err.map(|e| BufReader::new(e).lines().map_while(Result::ok));
        lines.and_then(Iterator::last).unwrap_or_default()
    });
    if let Some(out) = out {
        let mut pipe = BufReader::with_capacity(1 << 16, out);
        let mut looked = Instant::now();
        while let Some(jpeg) = next_frame(&mut pipe) {
            *lock(&shared.last) = Instant::now();
            shared.set(true, "");
            send.send_replace(Some(Arc::new(Frame { at: millis(), jpeg })));
            if looked.elapsed() > Duration::from_secs(2) {
                looked = Instant::now();
                collect(segments.as_mut(), shared)?;
            }
        }
    }
    let ended = lock(&shared.child).take();
    if let Some(mut child) = ended {
        match wait(&mut child, Duration::from_secs(8)) {
            Ok(_) | Err(Error::TooSlow) => {}
            Err(other) => return Err(other),
        }
    }
    collect(segments.as_mut(), shared)?;
    if let Some(list) = &segments {
        list.forget_list()?;
    }
    let words = last_words.join().unwrap_or_default();
    if words.is_empty() {
        Ok(())
    } else {
        Err(Error::Failed(plan.source.clean(&words)))
    }
}

fn collect(segments: Option<&mut Segments>, shared: &Shared) -> Result<(), Error> {
    if let Some(list) = segments {
        lock(&shared.segments).extend(list.finished()?);
    }
    Ok(())
}

/// 讀一張：標頭寫了長度，照長度拿。讀不到或格式不對就當作結束。
fn next_frame(pipe: &mut impl BufRead) -> Option<Vec<u8>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if pipe.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim().to_ascii_lowercase();
        if let Some(text) = line.strip_prefix("content-length:") {
            length = text.trim().parse::<usize>().ok().filter(|n| *n <= MAX_FRAME);
            length?;
        } else if line.is_empty() && length.is_some() {
            break;
        }
    }
    let mut data = vec![0; length?];
    pipe.read_exact(&mut data).ok()?;
    Some(data)
}
