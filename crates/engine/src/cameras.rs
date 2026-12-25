//! 讓正在跑的攝影機和設定一致：新的打開、改過的重開、停用的關掉。

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, PoisonError};

use detect::Detector;
use media::{Feed, Frame, Plan, Segment, Source};
use model::{Camera, Draft, Severity, Task, Trained, kinds};
use store::Saved;

use crate::seat::{Clarity, Seat};
use crate::{Engine, Eyes, lock, now, watcher};

/// 斷線多久才發警報
const OFFLINE: i64 = 60;

#[derive(Default)]
pub struct Cameras {
    pub feeds: BTreeMap<i64, Seat>,
    /// 目前生效的任務；內容沒變就不打擾正在算的規則
    pub tasks: Arc<Vec<Saved<Task>>>,
    pub places: Arc<BTreeMap<i64, Camera>>,
}

impl Engine {
    pub(crate) fn tend_cameras(&self) -> store::Result<()> {
        self.choose_eyes()?;
        let tasks: Vec<Saved<Task>> = self
            .store
            .docs::<Task>()?
            .into_iter()
            .filter(|t| t.body.active)
            .collect();
        let places: BTreeMap<i64, Camera> = self
            .store
            .docs::<Camera>()?
            .into_iter()
            .map(|c| (c.id, c.body))
            .collect();
        let wanted: BTreeMap<i64, Plan> = places
            .iter()
            .filter(|(_, c)| c.active && !c.url.is_empty())
            .filter_map(|(id, c)| {
                let source = Source::parse(&c.url, &self.store.folder().join("videos"))?;
                let record = c.record.then(|| self.store.recording_file(&id.to_string()));
                Some((
                    *id,
                    Plan {
                        ffmpeg: self.options.ffmpeg.clone(),
                        source,
                        fps: c.fps,
                        record,
                    },
                ))
            })
            .collect();
        let closed: Vec<(i64, Seat)> = {
            let mut all = lock(&self.cameras);
            let same = |a: &[Saved<Task>], b: &[Saved<Task>]| {
                a.iter()
                    .map(|t| (t.id, t.version))
                    .eq(b.iter().map(|t| (t.id, t.version)))
            };
            if !same(&all.tasks, &tasks) {
                all.tasks = Arc::new(tasks);
            }
            all.places = Arc::new(places);
            let gone: Vec<i64> = all
                .feeds
                .iter()
                .filter(|(id, s)| wanted.get(id) != Some(&s.feed.plan))
                .map(|(id, _)| *id)
                .collect();
            gone.into_iter()
                .filter_map(|id| Some((id, all.feeds.remove(&id)?)))
                .collect()
        };
        // 收尾要等 ffmpeg 寫完，不能占著鎖
        for (id, seat) in closed {
            self.keep(id, &seat.close())?;
        }
        let mut saved = Vec::new();
        let mut offline = Vec::new();
        {
            let mut all = lock(&self.cameras);
            for (id, plan) in wanted {
                all.feeds.entry(id).or_insert_with(|| self.open(id, plan));
            }
            for (id, seat) in &mut all.feeds {
                seat.feed.watch_over();
                saved.push((*id, seat.feed.take_segments()));
                let health = seat.feed.health();
                if health.up {
                    seat.told = false;
                } else if !seat.told && now() - health.since >= OFFLINE {
                    seat.told = true;
                    offline.push((*id, health));
                }
            }
        }
        for (id, parts) in saved {
            self.keep(id, &parts)?;
        }
        for (id, health) in offline {
            self.alarm(&Draft {
                source_id: format!("offline-{id}-{}", health.since),
                kind: kinds::CAMERA_OFFLINE.into(),
                channel_id: id.to_string(),
                channel_name: self.place(id),
                happened_at: health.since,
                severity: Severity::High,
                task: None,
                detail: health.problem,
                image: Err("斷線，沒有畫面".into()),
                areas: Vec::new(),
            })?;
        }
        self.check_clear()
    }

    /// 畫面太暗、太糊或被擋住，持續一陣子就發警報。
    fn check_clear(&self) -> store::Result<()> {
        let at = now();
        let due: Vec<(i64, Arc<Frame>)> = {
            let all = lock(&self.cameras);
            all.feeds
                .iter()
                .filter(|(id, s)| s.clarity.due(at) && all.places.get(id).is_some_and(|c| c.clear))
                .filter_map(|(id, s)| Some((*id, s.feed.frames().borrow().clone()?)))
                .collect()
        };
        for (id, frame) in due {
            // 解不開的畫面不是「看不清楚」，留給斷線那邊處理
            let Ok(picture) = image::load_from_memory(&frame.jpeg) else {
                continue;
            };
            let problem = detect::quality::judge(&picture);
            let told = lock(&self.cameras)
                .feeds
                .get_mut(&id)
                .and_then(|s| s.clarity.see(at, problem));
            if let Some((since, problem)) = told {
                self.alarm(&Draft {
                    source_id: format!("unclear-{id}-{since}"),
                    kind: kinds::CAMERA_UNCLEAR.into(),
                    channel_id: id.to_string(),
                    channel_name: self.place(id),
                    happened_at: since,
                    severity: Severity::Medium,
                    task: None,
                    detail: format!("畫面{problem}，已經超過一分鐘"),
                    image: Ok(frame.jpeg.clone()),
                    areas: Vec::new(),
                })?;
            }
        }
        Ok(())
    }

    fn open(&self, id: i64, plan: Plan) -> Seat {
        let feed = Feed::start(plan);
        let stop = Arc::new(AtomicBool::new(false));
        let thread = watcher::start(self, id, feed.frames(), Arc::clone(&stop));
        Seat {
            feed,
            stop,
            thread,
            told: false,
            clarity: Clarity::default(),
        }
    }

    pub(crate) fn keep(&self, camera: i64, parts: &[Segment]) -> store::Result<()> {
        parts.iter().try_for_each(|p| {
            self.store
                .add_recording(camera, p.start, p.end, &format!("{camera}/{}", p.file), p.bytes)
        })
    }

    pub(crate) fn close_cameras(&self) {
        let all = std::mem::take(&mut lock(&self.cameras).feeds);
        for (id, seat) in all {
            let kept = self.keep(id, &seat.close());
            self.report("攝影機", kept.err().map(|e| e.to_string()));
        }
    }

    pub(crate) fn place(&self, camera: i64) -> String {
        lock(&self.cameras)
            .places
            .get(&camera)
            .map_or_else(|| format!("攝影機 {camera}"), |c| c.name.clone())
    }

    pub(crate) fn alarm(&self, draft: &Draft) -> store::Result<i64> {
        self.store
            .save_event(self.store.own_device(), draft, now())
            .map(|(id, _)| id)
    }

    /// 換了使用中的模型就載入；載入失敗會留著原因，換掉之前不再重試。
    fn choose_eyes(&self) -> store::Result<()> {
        let chosen = self.store.docs::<Trained>()?.into_iter().find(|m| m.body.active);
        let current = match self.eyes() {
            Eyes::None => None,
            Eyes::Ready { id, .. } | Eyes::Broken { id, .. } => Some(id),
        };
        if chosen.as_ref().map(|c| c.id) == current {
            return Ok(());
        }
        let eyes = match chosen {
            None => Eyes::None,
            Some(c) => match Detector::open(&self.store.folder().join("models").join(&c.body.file), &c.body.classes) {
                Ok(detector) => Eyes::Ready {
                    id: c.id,
                    detector: Arc::new(detector),
                },
                Err(e) => Eyes::Broken {
                    id: c.id,
                    problem: e.to_string(),
                },
            },
        };
        self.report(
            "偵測模型",
            if let Eyes::Broken { problem, .. } = &eyes {
                Some(problem.clone())
            } else {
                None
            },
        );
        *self.eyes.write().unwrap_or_else(PoisonError::into_inner) = eyes;
        Ok(())
    }
}
