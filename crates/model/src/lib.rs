//! 所有層共用的資料長相。不碰檔案、網路、資料庫。

pub mod event;
pub mod kinds;

pub use event::{Action, Area, Device, Draft, Event, Pending, Reading, Status, Verdict};
