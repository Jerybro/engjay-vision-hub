//! 排隊給看圖模型看的事：任務的看圖步驟，和固定時間描述畫面。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use brain::{Brain, answers, asks, passes};
use media::Frame;
use model::{Area, Task};
use serde_json::{Map, Value};
use store::Saved;

use crate::{Engine, lock, now, watcher};

pub enum Look {
    Task(Box<Round>),
    Describe { camera: i64, frame: Arc<Frame> },
}

/// 一個任務從觸發到問完的一輪。
pub struct Round {
    pub task: Saved<Task>,
    /// 觸發的那張；警報存這張
    pub frame: Arc<Frame>,
    pub areas: Vec<Area>,
    /// 打過馬賽克的畫面；有的話存這張
    pub picture: Option<Vec<u8>>,
    /// 問到第幾步
    pub next: usize,
    pub notes: Vec<String>,
}

/// 每個任務看圖的狀況。
#[derive(Default)]
pub struct Turns(HashMap<i64, Turn>);

#[derive(Default)]
struct Turn {
    asking: bool,
    /// 上一次真的發警報：（任務版本, 時間）
    alarmed: Option<(i64, i64)>,
}

const DESCRIBE: &str =
    "這是監視器畫面。用一到兩句繁體中文描述看得到的人、車、物品、動作和異常，不要猜看不清楚的東西，不要開場白。";

impl Engine {
    /// 這個任務現在該不該問：上一輪還沒問完，或剛發過警報，就先不問。
    pub(crate) fn may_ask(&self, task: &Saved<Task>, seconds: i64) -> bool {
        let all = lock(&self.turns);
        all.0.get(&task.id).is_none_or(|turn| {
            let rested = turn
                .alarmed
                .is_none_or(|(version, at)| version != task.version || seconds - at >= i64::from(task.body.cooldown));
            !turn.asking && rested
        })
    }

    pub(crate) fn asking(&self, task: i64, asking: bool) {
        lock(&self.turns).0.entry(task).or_default().asking = asking;
    }

    /// 任務還在、還啟用、也沒被改過。
    fn still(&self, task: &Saved<Task>) -> Result<bool, String> {
        match self.store.doc::<Task>(task.id) {
            Ok(now) => Ok(now.version == task.version && now.body.active),
            Err(store::Error::NoDoc(_)) => Ok(false),
            Err(other) => Err(other.to_string()),
        }
    }
}

pub fn run(engine: &Engine, queue: &Receiver<Look>) {
    // 等著看下一步的，放旁邊，不擋其他任務
    let mut waiting: Vec<(i64, Box<Round>)> = Vec::new();
    while !engine.stopping() {
        let due = waiting.iter().position(|(at, _)| now() >= *at);
        let look = match due {
            Some(i) => Look::Task(waiting.swap_remove(i).1),
            None => match queue.recv_timeout(Duration::from_millis(300)) {
                Ok(look) => look,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return,
            },
        };
        let done = match (engine.brain.as_deref(), look) {
            (None, look) => {
                if let Look::Task(round) = look {
                    engine.asking(round.task.id, false);
                }
                Err("任務有看圖步驟，但還沒設定看圖模型".to_owned())
            }
            (Some(brain), Look::Describe { camera, frame }) => describe(engine, brain, camera, &frame),
            (Some(brain), Look::Task(round)) => {
                let id = round.task.id;
                match go_on(engine, brain, round) {
                    Ok(Some(later)) => {
                        waiting.push(later);
                        Ok(())
                    }
                    done => {
                        engine.asking(id, false);
                        done.map(|_finished| ())
                    }
                }
            }
        };
        engine.report("看圖模型", done.err());
    }
}

fn describe(engine: &Engine, brain: &Brain, camera: i64, frame: &Frame) -> Result<(), String> {
    let caption = brain.ask(DESCRIBE, &[&frame.jpeg], 300).map_err(|e| e.to_string())?;
    if engine.stopping() {
        return Ok(());
    }
    if caption.is_empty() {
        return Err("看圖模型回了空白".into());
    }
    // 算不出向量也把描述留著，至少可以用字找
    let (meaning, problem) = match brain.embed(&caption) {
        Ok(meaning) => (meaning, None),
        Err(e) => (None, Some(e.to_string())),
    };
    engine
        .store
        .add_scene(
            camera,
            frame.at / 1000,
            &frame.jpeg,
            &caption,
            brain.model(),
            meaning.as_deref(),
        )
        .map_err(|e| e.to_string())?;
    problem.map_or(Ok(()), Err)
}

/// 一步一步問；有一步不成立就停。要等就回傳（幾點再繼續, 這一輪）。全部成立才發警報，把回答附在警報上。
fn go_on(engine: &Engine, brain: &Brain, mut round: Box<Round>) -> Result<Option<(i64, Box<Round>)>, String> {
    let place = engine.place(round.task.body.camera);
    let seen = if round.next == 0 {
        Arc::clone(&round.frame)
    } else {
        engine.latest(round.task.body.camera).ok_or("等下一步時攝影機斷線了")?
    };
    while let Some(step) = round.task.body.steps.get(round.next) {
        if !engine.still(&round.task)? {
            return Ok(None);
        }
        let text = brain
            .ask(&asks(step, &place), &[&seen.jpeg], 800)
            .map_err(|e| e.to_string())?;
        let got = answers(&step.keys, &text).map_err(|e| e.to_string())?;
        if !passes(&step.pass, &got) {
            return Ok(None);
        }
        round.notes.push(show(&got));
        round.next += 1;
        if step.wait > 0 && round.next < round.task.body.steps.len() {
            return Ok(Some((now() + i64::from(step.wait), round)));
        }
    }
    // 問的時候可能剛好被停用，或平台正在關
    if engine.stopping() || !engine.still(&round.task)? {
        return Ok(None);
    }
    round.notes.retain(|n| !n.is_empty());
    let image = round.picture.take().unwrap_or_else(|| round.frame.jpeg.clone());
    let (task, at) = (&round.task, round.frame.at);
    let alarm = watcher::draft(task, &place, at, image, round.areas, round.notes.join("；"));
    engine.alarm(&alarm).map_err(|e| e.to_string())?;
    lock(&engine.turns).0.entry(task.id).or_default().alarmed = Some((task.version, at / 1000));
    Ok(None)
}

fn show(answers: &Map<String, Value>) -> String {
    let one = |(name, value): (&String, &Value)| match value {
        Value::Bool(yes) => format!("{name}：{}", if *yes { "是" } else { "否" }),
        Value::String(text) => format!("{name}：{text}"),
        other => format!("{name}：{other}"),
    };
    answers.iter().map(one).collect::<Vec<_>>().join("、")
}
