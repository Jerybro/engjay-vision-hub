//! 看一台攝影機：每張畫面偵測一次，套用這台的所有任務。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use chrono::{Datelike, Timelike};
use image::DynamicImage;
use media::Frame;
use model::{Area, Draft, Entry, Task};
use rules::{Track, Tracker, Watch};
use store::{Saved, Store};
use tokio::sync::watch;

use crate::looks::{Look, Round};
use crate::{Engine, Eyes, blur, lock};

/// 還有看圖步驟的任務：模型說不成立或沒回，過幾秒就再問；真正的警報間隔由看圖那邊算
const ASK_AGAIN: u32 = 10;

type Frames = watch::Receiver<Option<Arc<Frame>>>;

/// 一個任務目前算到哪裡。
struct Job {
    version: i64,
    watch: Option<Watch>,
    next_look: i64,
}

pub fn start(engine: &Engine, camera: i64, frames: Frames, stop: Arc<AtomicBool>) -> Option<JoinHandle<()>> {
    let engine = engine.itself()?;
    Some(std::thread::spawn(move || {
        let mut watcher = Watcher {
            engine: &engine,
            camera,
            tracker: Tracker::default(),
            jobs: HashMap::new(),
            described: 0,
            model: None,
        };
        let mut last = 0;
        while !stop.load(Ordering::Relaxed) && !engine.stopping() {
            // 只看最新的一張；算不完就跳過中間的，不會越積越慢
            let frame = frames.borrow().clone().filter(|f| f.at != last);
            let Some(frame) = frame else {
                std::thread::sleep(Duration::from_millis(20));
                continue;
            };
            last = frame.at;
            let done = watcher.see(&frame);
            engine.report("看畫面", done.err());
        }
    }))
}

struct Watcher<'a> {
    engine: &'a Engine,
    camera: i64,
    tracker: Tracker,
    jobs: HashMap<i64, Job>,
    described: i64,
    model: Option<i64>,
}

pub fn on_duty(store: &Store, task: &Task, at: i64) -> bool {
    let local = store.local(at);
    model::task::in_schedule(
        &task.schedule,
        local.weekday().number_from_monday(),
        local.hour() * 60 + local.minute(),
    )
}

impl Watcher<'_> {
    fn see(&mut self, frame: &Arc<Frame>) -> Result<(), String> {
        let engine = self.engine;
        let (tasks, describe) = {
            let all = lock(&engine.cameras);
            (
                Arc::clone(&all.tasks),
                all.places.get(&self.camera).map_or(0, |c| c.describe),
            )
        };
        let seconds = frame.at / 1000;
        if describe > 0 && engine.brain.is_some() && seconds - self.described >= i64::from(describe) {
            self.described = seconds;
            engine.look(Look::Describe {
                camera: self.camera,
                frame: Arc::clone(frame),
            });
        }
        let mine: Vec<&Saved<Task>> = tasks.iter().filter(|t| t.body.camera == self.camera).collect();
        self.jobs
            .retain(|id, job| mine.iter().any(|t| t.id == *id && t.version == job.version));
        for task in &mine {
            self.jobs.entry(task.id).or_insert_with(|| Job {
                version: task.version,
                watch: match &task.body.entry {
                    Entry::Objects(rule) => {
                        let gap = task.body.cooldown;
                        let gap = if task.body.steps.is_empty() {
                            gap
                        } else {
                            gap.min(ASK_AGAIN)
                        };
                        Some(Watch::new(rule.clone(), gap))
                    }
                    Entry::Every { .. } => None,
                },
                next_look: 0,
            });
        }
        let on: Vec<&Saved<Task>> = mine
            .into_iter()
            .filter(|t| on_duty(&engine.store, &t.body, seconds))
            .collect();
        for task in &on {
            if let (Entry::Every { seconds: every }, Some(job)) = (&task.body.entry, self.jobs.get_mut(&task.id))
                && seconds >= job.next_look
            {
                job.next_look = seconds + i64::from(*every);
                if engine.may_ask(task, seconds) {
                    engine.look(round(task, frame, Vec::new(), String::new(), None));
                }
            }
        }
        if !on.iter().any(|t| matches!(t.body.entry, Entry::Objects(_))) {
            return Ok(());
        }
        let Eyes::Ready { id, detector } = engine.eyes() else {
            return Err("有任務要偵測物件，但還沒有可以用的模型".into());
        };
        if self.model.replace(id) != Some(id) {
            self.tracker = Tracker::default(); // 換模型後，舊的追蹤對不起來
        }
        let picture = image::load_from_memory(&frame.jpeg).map_err(|e| e.to_string())?;
        let least = on.iter().filter_map(|t| {
            if let Entry::Objects(o) = &t.body.entry {
                Some(o.confidence)
            } else {
                None
            }
        });
        let found = detector
            .find(&picture, least.fold(1.0, f32::min))
            .map_err(|e| e.to_string())?;
        let tracks = self.tracker.update(frame.at, &found);
        for task in on {
            let Some(watch) = self.jobs.get_mut(&task.id).and_then(|j| j.watch.as_mut()) else {
                continue;
            };
            let (fired, crossed) = watch.update(frame.at, &tracks);
            if crossed.to_left + crossed.to_right > 0 {
                engine
                    .store
                    .add_crossings(task.id, self.camera, seconds, crossed.to_right, crossed.to_left)
                    .map_err(|e| e.to_string())?;
            }
            if let Some(fired) = fired
                && (task.body.steps.is_empty() || engine.may_ask(task, seconds))
            {
                let safe = if task.body.blur {
                    Some(hide_heads(&picture, &tracks)?)
                } else {
                    None
                };
                if task.body.steps.is_empty() {
                    let image = safe.unwrap_or_else(|| frame.jpeg.clone());
                    engine
                        .alarm(&draft(
                            task,
                            &engine.place(self.camera),
                            frame.at,
                            image,
                            fired.areas,
                            fired.note,
                        ))
                        .map_err(|e| e.to_string())?;
                } else {
                    engine.look(round(task, frame, fired.areas, fired.note, safe));
                }
            }
        }
        Ok(())
    }
}

fn round(task: &Saved<Task>, frame: &Arc<Frame>, areas: Vec<Area>, note: String, picture: Option<Vec<u8>>) -> Look {
    Look::Task(Box::new(Round {
        task: task.clone(),
        frame: Arc::clone(frame),
        areas,
        picture,
        next: 0,
        notes: vec![note],
    }))
}

/// 自己訓練的模型可能用中文當類別名稱
fn is_person(label: &str) -> bool {
    ["person", "人", "人員", "行人"].contains(&label)
}

fn hide_heads(picture: &DynamicImage, tracks: &[Track]) -> Result<Vec<u8>, String> {
    let people: Vec<Area> = tracks.iter().filter(|t| is_person(&t.label)).map(|t| t.area).collect();
    let mut copy = picture.clone();
    blur::heads(&mut copy, &people)
        .and_then(|()| blur::jpeg(&copy))
        .map_err(|e| e.to_string())
}

pub fn draft(task: &Saved<Task>, place: &str, at: i64, image: Vec<u8>, areas: Vec<Area>, detail: String) -> Draft {
    Draft {
        source_id: format!("task-{}-{at}", task.id),
        kind: task.body.kind.clone(),
        channel_id: task.body.camera.to_string(),
        channel_name: place.to_owned(),
        happened_at: at / 1000,
        severity: task.body.severity,
        task: Some(task.id),
        detail,
        image: Ok(image),
        areas,
    }
}
