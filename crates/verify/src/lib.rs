//! AI 複核：把警報影像交給看圖模型，問它畫面支不支持這個警報。只寫 AI 的看法，不改人的判斷。

mod answer;
mod vlm;

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use model::Verdict;
use store::Store;

pub use answer::read_answer;
pub use vlm::Vlm;

const IDLE: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
pub struct Opinion {
    pub verdict: Verdict,
    pub reason: String,
    pub caption: String,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// 等一下再試就可能好
    #[error("看圖模型暫時連不上：{0}")]
    Offline(String),
    #[error("看圖模型拒絕這個請求（{0}）")]
    Refused(u16),
    #[error("看圖模型沒有照格式回答：{0}")]
    BadAnswer(&'static str),
    #[error("讀不到影像檔：{0}")]
    Image(#[from] std::io::Error),
}

pub trait Judge: Send + Sync + 'static {
    fn model(&self) -> &str;
    fn ask(&self, image: &Path, kind: &str, channel: &str) -> Result<Opinion, Error>;
}

/// 背景一次複核一筆，新的先做。
pub struct Worker {
    stop: Sender<()>,
    problem: Arc<Mutex<String>>,
}

impl Worker {
    pub fn start(store: Arc<Store>, judge: Arc<dyn Judge>) -> Self {
        let (stop, stopped) = channel();
        let problem = Arc::new(Mutex::new(String::new()));
        let shared = Arc::clone(&problem);
        std::thread::spawn(move || run(&store, judge.as_ref(), &stopped, &shared));
        Self { stop, problem }
    }

    /// 最近一次遇到的問題；正常就是空的。
    pub fn problem(&self) -> String {
        self.problem.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// 通知停下。正在問的那一筆不等它，重開後會再做一次。
    pub fn stop(&self) {
        self.stop.send(()).ok(); // 執行緒已經結束也算停下了
    }
}

fn run(store: &Store, judge: &dyn Judge, stopped: &Receiver<()>, problem: &Mutex<String>) {
    loop {
        let (worked, note) = match step(store, judge) {
            Ok(worked) => worked,
            Err(error) => (false, error.to_string()), // 資料庫暫時被占用：記下來，等一下再試
        };
        *problem.lock().unwrap_or_else(PoisonError::into_inner) = note;
        let wait = if worked { Duration::ZERO } else { IDLE };
        if !matches!(stopped.recv_timeout(wait), Err(RecvTimeoutError::Timeout)) {
            return;
        }
    }
}

/// 做一筆。回傳（有沒有做成, 要給人看的問題）。連不上時不把警報標成失敗，留著等。
pub fn step(store: &Store, judge: &dyn Judge) -> store::Result<(bool, String)> {
    let Some(event) = store.next_unverified()? else {
        return Ok((false, String::new()));
    };
    let asked = match store.image_path(event.id) {
        Ok(image) => judge.ask(&image, &event.kind, &event.channel_name),
        Err(store::Error::NoImage) => Err(Error::Image(std::io::ErrorKind::NotFound.into())),
        Err(other) => return Err(other),
    };
    let (opinion, problem) = match asked {
        Ok(opinion) => (opinion, String::new()),
        Err(error @ Error::Offline(_)) => return Ok((false, error.to_string())),
        Err(error) => {
            let text = error.to_string();
            (
                Opinion {
                    verdict: Verdict::Failed,
                    reason: text.clone(),
                    caption: String::new(),
                },
                text,
            )
        }
    };
    store.set_verdict(
        event.id,
        opinion.verdict,
        &opinion.reason,
        &opinion.caption,
        judge.model(),
    )?;
    Ok((true, problem))
}
