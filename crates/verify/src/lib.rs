//! AI 複核：把警報影像交給看圖模型，問它畫面支不支持這個警報。只寫 AI 的看法，不改人的判斷。

mod answer;

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use brain::Brain;
use model::{Verdict, kinds};
use store::Store;

pub use answer::read_answer;

const IDLE: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq)]
pub struct Opinion {
    pub verdict: Verdict,
    pub reason: String,
    pub caption: String,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Brain(#[from] brain::Error),
    #[error("讀不到影像檔：{0}")]
    Image(#[from] std::io::Error),
}

fn prompt(kind: &str, channel: &str) -> String {
    format!(
        "這是監視器在「{channel}」拍到的畫面，系統發出「{}」警報。\n請確認：{}？\n\
         只看畫面裡真的看得到的東西，看不清楚就回答 unsure，不要猜。\n只輸出一個 JSON 物件，不要有其他文字：\n\
         {{\"answer\": \"yes 或 no 或 unsure\", \"reason\": \"一句話理由\", \"caption\": \"一句話描述畫面裡的人、物、動作\"}}\n\
         reason 和 caption 用繁體中文。",
        kinds::name(kind),
        kinds::question(kind)
    )
}

fn ask(brain: &Brain, image: &Path, kind: &str, channel: &str) -> Result<Opinion, Error> {
    let picture = std::fs::read(image)?;
    read_answer(&brain.ask(&prompt(kind, channel), &[&picture], 1000)?)
}

/// 背景一次複核一筆，新的先做。
pub struct Worker {
    stop: Sender<()>,
    problem: Arc<Mutex<String>>,
}

impl Worker {
    pub fn start(store: Arc<Store>, brain: Arc<Brain>) -> Self {
        let (stop, stopped) = channel();
        let problem = Arc::new(Mutex::new(String::new()));
        let shared = Arc::clone(&problem);
        std::thread::spawn(move || run(&store, &brain, &stopped, &shared));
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

/// 模型一直回不了的先放一邊，讓別的先做；放滿或沒別的了就再試一次。
#[derive(Default)]
pub struct Later(Vec<i64>);

const LATER: usize = 20;

fn run(store: &Store, brain: &Brain, stopped: &Receiver<()>, problem: &Mutex<String>) {
    let mut later = Later::default();
    loop {
        let (worked, note) = match step(store, brain, &mut later) {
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
pub fn step(store: &Store, brain: &Brain, later: &mut Later) -> store::Result<(bool, String)> {
    if later.0.len() >= LATER {
        later.0.clear();
    }
    let Some(event) = store.next_unverified(&later.0)? else {
        later.0.clear();
        return Ok((false, String::new()));
    };
    let asked = match store.image_path(event.id) {
        Ok(image) => ask(brain, &image, &event.kind, &event.channel_name),
        Err(store::Error::NoImage) => Err(Error::Image(std::io::ErrorKind::NotFound.into())),
        Err(other) => return Err(other),
    };
    let (opinion, problem) = match asked {
        Ok(opinion) => (opinion, String::new()),
        Err(error @ Error::Brain(brain::Error::Offline(_))) => {
            later.0.push(event.id);
            return Ok((false, error.to_string()));
        }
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
        brain.model(),
    )?;
    Ok((true, problem))
}
