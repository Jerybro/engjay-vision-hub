//! 用文字找影片、把一段時間整理成摘要、回答問題。答案只能根據查到的資料，引用的編號由程式核對。

mod scenes;
mod talk;

use std::collections::BTreeMap;

pub use scenes::{Hit, find};
pub use talk::{Answer, Source, answer, digest};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] store::Error),
    #[error(transparent)]
    Brain(#[from] brain::Error),
}

/// 這個人看得到的攝影機：編號和名稱。
pub type Visible = BTreeMap<i64, String>;
