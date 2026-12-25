//! 訓練交給外部程式做，這裡負責備好資料、看進度、收結果。
//!
//! 約定：執行「程式 資料夾 輸出.onnx」，資料夾裡有 data.yaml；成功要結束碼 0，並寫好輸出檔。

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};

use model::{Dataset, Trained};
use serde::Serialize;
use store::Store;

use crate::{Error, export};

const LINES: usize = 200;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Training {
    pub running: bool,
    pub dataset: Option<i64>,
    /// 做完了：成功是新模型的編號，失敗是原因
    pub model: Option<i64>,
    pub problem: Option<String>,
    pub log: Vec<String>,
}

pub struct Trainer {
    /// 由啟動這個程式的人用環境變數設定；網頁上改不了，所以不會變成任意執行指令
    command: Vec<String>,
    state: Arc<Mutex<Training>>,
}

fn lock(state: &Mutex<Training>) -> std::sync::MutexGuard<'_, Training> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Trainer {
    pub fn new(command: Vec<String>) -> Self {
        Self {
            command,
            state: Arc::default(),
        }
    }

    pub fn ready(&self) -> bool {
        !self.command.is_empty()
    }

    pub fn state(&self) -> Training {
        lock(&self.state).clone()
    }

    pub fn start(&self, store: Arc<Store>, dataset: i64, about: Dataset, name: String, now: i64) -> Result<(), Error> {
        export::approved(&store, dataset)?;
        {
            let mut state = lock(&self.state);
            if state.running {
                return Err(Error::Busy);
            }
            *state = Training {
                running: true,
                dataset: Some(dataset),
                ..Training::default()
            };
        }
        let (state, command) = (Arc::clone(&self.state), self.command.clone());
        std::thread::spawn(move || {
            let done = run(&store, &command, dataset, &about, name, now, &state);
            let mut state = lock(&state);
            state.running = false;
            match done {
                Ok(id) => state.model = Some(id),
                Err(e) => state.problem = Some(e),
            }
        });
        Ok(())
    }
}

fn run(
    store: &Store,
    command: &[String],
    dataset: i64,
    about: &Dataset,
    name: String,
    now: i64,
    state: &Mutex<Training>,
) -> Result<i64, String> {
    let (program, words) = command.split_first().ok_or("沒有設定訓練程式")?;
    let work: PathBuf = store.folder().join("training").join(now.to_string());
    let work = std::path::absolute(work).map_err(|e| e.to_string())?;
    export::folder(store, dataset, about, &work).map_err(|e| e.to_string())?;
    let result = work.join("model.onnx");
    let mut order = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        order.creation_flags(NO_WINDOW);
    }
    let mut child = order
        .args(words)
        .arg(&work)
        .arg(&result)
        .env("PYTHONUTF8", "1") // 中文 Windows 的 Python 預設不是 UTF-8
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("訓練程式開不起來：{e}"))?;
    let follow = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        for line in pipe
            .into_iter()
            .flat_map(|p| BufReader::new(p).split(b'\n').map_while(Result::ok))
        {
            // 程式可能用別種編碼印中文；看不懂的字變成問號就好，不能因此停下來
            let line = String::from_utf8_lossy(&line).trim_end().to_owned();
            let mut state = lock(state);
            state.log.push(line);
            let extra = state.log.len().saturating_sub(LINES);
            state.log.drain(..extra);
        }
    };
    let (out, err) = (child.stdout.take(), child.stderr.take());
    std::thread::scope(|scope| {
        scope.spawn(|| follow(out.map(|p| Box::new(p) as _)));
        follow(err.map(|p| Box::new(p) as _));
    });
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("訓練程式失敗（{status}），原因看下面的紀錄"));
    }
    let file = format!("trained-{now}.onnx");
    std::fs::rename(&result, store.folder().join("models").join(&file))
        .map_err(|e| format!("訓練程式沒有產生模型：{e}"))?;
    let trained = Trained {
        name,
        note: format!("由資料集「{}」訓練", about.name),
        file,
        classes: about.classes.clone(),
        active: false,
        score: None,
    };
    store.add_doc(&trained, now).map_err(|e| e.to_string())
}
