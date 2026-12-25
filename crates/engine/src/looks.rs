//! 排隊給看圖模型看的事：任務的看圖步驟，和固定時間描述畫面。

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use brain::{Brain, answers, asks, passes};
use media::Frame;
use model::{Area, Entry};
use serde_json::{Map, Value};
use store::Saved;

use crate::{Engine, now, watcher};

pub enum Look {
    Task {
        task: Box<Saved<model::Task>>,
        frame: Arc<Frame>,
        areas: Vec<Area>,
        note: String,
        /// 打過馬賽克的畫面；有的話存這張
        picture: Option<Vec<u8>>,
    },
    Describe {
        camera: i64,
        frame: Arc<Frame>,
    },
}

const DESCRIBE: &str =
    "這是監視器畫面。用一到兩句繁體中文描述看得到的人、車、物品、動作和異常，不要猜看不清楚的東西，不要開場白。";

pub fn run(engine: &Engine, queue: &Receiver<Look>) {
    // 每個任務上一次發警報的時間；沒有物件規則的任務要自己管間隔
    let mut fired: HashMap<i64, i64> = HashMap::new();
    while !engine.stopping() {
        let look = match queue.recv_timeout(Duration::from_millis(300)) {
            Ok(look) => look,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let Some(brain) = engine.brain.clone() else {
            engine.report("看圖模型", Some("任務有看圖步驟，但還沒設定看圖模型".into()));
            continue;
        };
        let done = match look {
            Look::Describe { camera, frame } => describe(engine, &brain, camera, &frame),
            Look::Task {
                task,
                frame,
                areas,
                note,
                picture,
            } => {
                let rested = fired
                    .get(&task.id)
                    .is_none_or(|at| frame.at / 1000 - at >= i64::from(task.body.cooldown));
                if rested || matches!(task.body.entry, Entry::Objects(_)) {
                    steps(engine, &brain, &task, &frame, areas, note, picture).map(|did| {
                        if did {
                            fired.insert(task.id, frame.at / 1000);
                        }
                    })
                } else {
                    Ok(())
                }
            }
        };
        engine.report("看圖模型", done.err());
    }
}

fn describe(engine: &Engine, brain: &Brain, camera: i64, frame: &Frame) -> Result<(), String> {
    let caption = brain.ask(DESCRIBE, &[&frame.jpeg], 300).map_err(|e| e.to_string())?;
    if caption.is_empty() {
        return Err("看圖模型回了空白".into());
    }
    let meaning = brain.embed(&caption).map_err(|e| e.to_string())?;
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
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 一步一步問；有一步不成立就停。全部成立才發警報，把回答附在警報上。
fn steps(
    engine: &Engine,
    brain: &Brain,
    task: &Saved<model::Task>,
    frame: &Arc<Frame>,
    areas: Vec<Area>,
    note: String,
    picture: Option<Vec<u8>>,
) -> Result<bool, String> {
    let place = engine.place(task.body.camera);
    let mut seen = Arc::clone(frame);
    let mut notes = vec![note];
    for (i, step) in task.body.steps.iter().enumerate() {
        if i > 0 {
            let wait = task.body.steps.get(i - 1).map_or(0, |s| s.wait);
            if wait > 0 {
                let until = now() + i64::from(wait);
                while now() < until && !engine.stopping() {
                    std::thread::sleep(Duration::from_millis(200));
                }
                seen = engine.latest(task.body.camera).ok_or("等下一步時攝影機斷線了")?;
            }
        }
        let text = brain
            .ask(&asks(step, &place), &[&seen.jpeg], 800)
            .map_err(|e| e.to_string())?;
        let got = answers(&step.keys, &text).map_err(|e| e.to_string())?;
        if !passes(&step.pass, &got) {
            return Ok(false);
        }
        notes.push(show(&got));
    }
    notes.retain(|n| !n.is_empty());
    let image = picture.unwrap_or_else(|| frame.jpeg.clone());
    let alarm = watcher::draft(task, &place, frame.at, image, areas, notes.join("；"));
    engine.alarm(&alarm).map_err(|e| e.to_string())?;
    Ok(true)
}

fn show(answers: &Map<String, Value>) -> String {
    let one = |(name, value): (&String, &Value)| match value {
        Value::Bool(yes) => format!("{name}：{}", if *yes { "是" } else { "否" }),
        Value::String(text) => format!("{name}：{text}"),
        other => format!("{name}：{other}"),
    };
    answers.iter().map(one).collect::<Vec<_>>().join("、")
}
