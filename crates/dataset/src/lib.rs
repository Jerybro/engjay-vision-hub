//! 資料集：匯出成訓練工具看得懂的格式、量模型準不準、叫外部的訓練程式。

mod export;
mod import;
mod score;
mod train;

pub use export::{folder, zipped};
pub use import::Import;
pub use score::{ClassScore, Score, measure};
pub use train::{Trainer, Training};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] store::Error),
    #[error("檔案讀寫失敗：{0}")]
    File(#[from] std::io::Error),
    #[error("壓縮失敗：{0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("資料格式損壞：{0}")]
    Json(#[from] serde_json::Error),
    #[error("偵測失敗：{0}")]
    Detect(#[from] detect::Error),
    #[error("匯入失敗：{0}")]
    Import(String),
    #[error("還沒有審核通過的影像")]
    Empty,
    #[error("已經有一個訓練在跑")]
    Busy,
}
