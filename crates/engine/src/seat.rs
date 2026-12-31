use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use media::Feed;

/// 畫面看不清楚多久了。
#[derive(Default)]
pub struct Clarity {
    /// 從什麼時候開始、什麼原因
    since: Option<(i64, &'static str)>,
    checked: i64,
    told: bool,
}

/// 每隔幾秒檢查一次、連續多久看不清楚才發警報；車燈閃過、有人走過鏡頭前不算
const EVERY: i64 = 10;
const UNCLEAR: i64 = 60;

impl Clarity {
    pub const fn due(&self, now: i64) -> bool {
        now - self.checked >= EVERY
    }

    /// 該發警報時回傳（開始時間, 原因）；同一次只發一次，清楚了才重來。
    pub fn see(&mut self, now: i64, problem: Option<&'static str>) -> Option<(i64, &'static str)> {
        self.checked = now;
        let Some(problem) = problem else {
            *self = Self {
                checked: now,
                ..Self::default()
            };
            return None;
        };
        let (since, _) = *self.since.get_or_insert((now, problem));
        if self.told || now - since < UNCLEAR {
            return None;
        }
        self.told = true;
        Some((since, problem))
    }
}

/// 一台正在運作的攝影機：影像，和看它的那條執行緒。
pub struct Seat {
    pub feed: Feed,
    pub stop: Arc<AtomicBool>,
    pub thread: Option<JoinHandle<()>>,
    /// 斷線警報發過了，接回來之前不再發
    pub told: bool,
    pub clarity: Clarity,
}

impl Seat {
    pub fn close(mut self) -> Vec<media::Segment> {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
        self.feed.stop()
    }
}

#[cfg(test)]
mod tests {
    use super::Clarity;

    #[test]
    fn only_a_lasting_problem_is_told_and_only_once() {
        let mut c = Clarity::default();
        assert_eq!(c.see(0, Some("太暗")), None);
        assert_eq!(c.see(50, Some("太暗")), None);
        assert_eq!(c.see(60, Some("太暗")), Some((0, "太暗")));
        assert_eq!(c.see(70, Some("太暗")), None, "發過了");
        assert_eq!(c.see(80, None), None);
        assert_eq!(c.see(130, Some("太模糊")), None, "清楚過就重新算");
        assert_eq!(c.see(190, Some("太模糊")), Some((130, "太模糊")));
    }
}
