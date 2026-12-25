//! 影像：接攝影機、切成一張張畫面、錄影、剪片段。實際的解碼交給 ffmpeg。

mod clip;
mod feed;
mod pattern;
mod segments;
mod source;

pub use clip::{Piece, export};
pub use feed::{Feed, Frame, Health, Plan};
pub use segments::{Segment, Segments};
pub use source::{Source, snapshot};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("找不到 ffmpeg，請先安裝或設定 HUB_FFMPEG：{0}")]
    NoFfmpeg(std::io::Error),
    #[error("檔案讀寫失敗：{0}")]
    File(#[from] std::io::Error),
    #[error("影像處理失敗：{0}")]
    Failed(String),
    #[error("等太久沒有畫面")]
    TooSlow,
}
