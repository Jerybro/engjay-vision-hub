//! 一直在跑的部分：接攝影機、偵測、套規則、看圖步驟、描述畫面、存錄影、送通知、清舊檔。
//!
//! 每台攝影機一條執行緒看畫面；看圖模型比較慢，另外排隊；其他固定時間做的事由一條執行緒輪流做。

mod blur;
mod cameras;
mod housekeeping;
mod looks;
mod notices;
mod recover;
mod seat;
mod watcher;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError, RwLock, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use brain::Brain;
use detect::Detector;
use media::{Frame, Health};
use serde::Serialize;
use store::Store;
use tokio::sync::watch;

pub use housekeeping::Machine;
pub use notices::message;

use cameras::Cameras;
use looks::{Look, Turns};
use notices::Sending;

/// 排隊等看圖模型的上限；滿了就放掉新的，並讓人看得到
const LOOKS: usize = 32;

#[derive(Clone, Debug)]
pub struct Options {
    pub ffmpeg: PathBuf,
    /// 通知裡的連結開頭，例如 http://10.0.0.5:8720；空的就不附連結
    pub public_url: String,
}

/// 目前拿來偵測的模型。
#[derive(Clone)]
pub enum Eyes {
    None,
    Ready { id: i64, detector: Arc<Detector> },
    Broken { id: i64, problem: String },
}

pub struct Engine {
    pub(crate) store: Arc<Store>,
    pub(crate) brain: Option<Arc<Brain>>,
    pub(crate) options: Options,
    pub(crate) cameras: Mutex<Cameras>,
    pub(crate) eyes: RwLock<Eyes>,
    looks: SyncSender<Look>,
    pub(crate) turns: Mutex<Turns>,
    pub(crate) sending: Mutex<Sending>,
    /// 各部分最近一次的問題；好了就清掉
    problems: Mutex<BTreeMap<&'static str, String>>,
    machine: Mutex<Machine>,
    stop: AtomicBool,
    threads: Mutex<Vec<JoinHandle<()>>>,
    this: Weak<Self>,
}

pub(crate) fn lock<T>(what: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[derive(Clone, Debug, Serialize)]
pub struct CameraHealth {
    pub up: bool,
    pub since: i64,
    pub problem: String,
}

impl From<Health> for CameraHealth {
    fn from(h: Health) -> Self {
        Self {
            up: h.up,
            since: h.since,
            problem: h.problem,
        }
    }
}

type Work = Box<dyn FnOnce(&Engine) + Send>;

impl Engine {
    pub fn start(store: Arc<Store>, brain: Option<Arc<Brain>>, options: Options) -> Arc<Self> {
        let (looks, queue) = sync_channel(LOOKS);
        let engine = Arc::new_cyclic(|this| Self {
            store,
            brain,
            options,
            cameras: Mutex::default(),
            eyes: RwLock::new(Eyes::None),
            looks,
            turns: Mutex::default(),
            sending: Mutex::default(),
            problems: Mutex::default(),
            machine: Mutex::default(),
            stop: AtomicBool::new(false),
            threads: Mutex::default(),
            this: Weak::clone(this),
        });
        engine.report("收拾上次留下的檔案", engine.recover().err().map(|e| e.to_string()));
        // 這條不列入關閉時要等的：模型可能一兩分鐘才回，回來發現在關就不會再做事
        let looker = Arc::clone(&engine);
        std::thread::spawn(move || looks::run(&looker, &queue));
        let work: [Work; 3] = [
            Box::new(|e| e.every(Duration::from_secs(1), "攝影機", Engine::tend_cameras)),
            Box::new(|e| e.every(Duration::from_secs(2), "通知", Engine::send_notices)),
            Box::new(|e| e.every(Duration::from_secs(5), "整理", Engine::keep_house)),
        ];
        for job in work {
            let engine_too = Arc::clone(&engine);
            lock(&engine.threads).push(std::thread::spawn(move || job(&engine_too)));
        }
        engine
    }

    /// 給新開的執行緒帶走。
    pub(crate) fn itself(&self) -> Option<Arc<Self>> {
        self.this.upgrade()
    }

    pub(crate) fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// 固定時間做一件事；失敗就記下來，下一輪再試。
    fn every(&self, pause: Duration, name: &'static str, work: fn(&Self) -> store::Result<()>) {
        while !self.stopping() {
            self.report(name, work(self).err().map(|e| e.to_string()));
            let mut left = pause;
            while !left.is_zero() && !self.stopping() {
                let nap = left.min(Duration::from_millis(200));
                std::thread::sleep(nap);
                left -= nap;
            }
        }
    }

    pub(crate) fn report(&self, name: &'static str, problem: Option<String>) {
        let mut all = lock(&self.problems);
        match problem {
            Some(text) => all.insert(name, text),
            None => all.remove(name),
        };
    }

    pub fn problems(&self) -> BTreeMap<&'static str, String> {
        lock(&self.problems).clone()
    }

    pub fn machine(&self) -> Machine {
        lock(&self.machine).clone()
    }

    pub fn eyes(&self) -> Eyes {
        self.eyes.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn health(&self) -> BTreeMap<i64, CameraHealth> {
        lock(&self.cameras)
            .feeds
            .iter()
            .map(|(id, seat)| (*id, seat.feed.health().into()))
            .collect()
    }

    /// 即時畫面；攝影機沒開或沒接影像就沒有。
    pub fn frames(&self, camera: i64) -> Option<watch::Receiver<Option<Arc<Frame>>>> {
        lock(&self.cameras).feeds.get(&camera).map(|seat| seat.feed.frames())
    }

    pub fn latest(&self, camera: i64) -> Option<Arc<Frame>> {
        self.frames(camera)?.borrow().clone()
    }

    pub(crate) fn look(&self, look: Look) {
        let task = match &look {
            Look::Task(round) => Some(round.task.id),
            Look::Describe { .. } => None,
        };
        if let Some(id) = task {
            self.asking(id, true);
        }
        let full = self.looks.try_send(look).is_err();
        if let (true, Some(id)) = (full, task) {
            self.asking(id, false);
        }
        self.report(
            "看圖排隊",
            full.then(|| "看圖模型來不及，有些畫面沒看；請拉長間隔或減少任務".to_owned()),
        );
    }

    /// 停下所有工作，等錄影收尾。
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in std::mem::take(&mut *lock(&self.threads)) {
            thread.join().ok();
        }
        self.close_cameras();
        self.finish_sending();
    }
}
