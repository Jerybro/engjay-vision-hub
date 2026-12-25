use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use media::Feed;

/// 一台正在運作的攝影機：影像，和看它的那條執行緒。
pub struct Seat {
    pub feed: Feed,
    pub stop: Arc<AtomicBool>,
    pub thread: Option<JoinHandle<()>>,
    /// 斷線警報發過了，接回來之前不再發
    pub told: bool,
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
