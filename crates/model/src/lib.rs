//! 所有層共用的資料長相。不碰檔案、網路、資料庫。

/// 一組固定選項：代碼（存檔與 API 用）和中文名只寫在這裡一次。
macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($(#[$note:meta])* $item:ident = $code:literal, $label:literal;)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
        pub enum $name { $($(#[$note])* #[serde(rename = $code)] $item),+ }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$item),+];

            pub const fn code(self) -> &'static str {
                match self { $(Self::$item => $code),+ }
            }

            pub const fn label(self) -> &'static str {
                match self { $(Self::$item => $label),+ }
            }

            pub fn from_code(code: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|x| x.code() == code)
            }
        }
    };
}

pub mod address;
pub mod docs;
pub mod event;
pub mod kinds;
pub mod people;
pub mod task;

pub use docs::{
    Camera, Channel, Clip, Dataset, Doc, DocKind, KEEP_DAYS, Net, Order, OrderNote, OrderState, Route, Site, Trained,
};
pub use event::{Action, Area, Device, Draft, Event, Pending, Reading, Severity, Status, Verdict};
pub use people::{Audit, Key, Role, User};
pub use task::{
    Check, Compare, Direction, Entry, Key as AnswerKey, KeyKind, Objects, Point, Schedule, Slot, Step, Task, Test, Zone,
};

/// 檢查長度用；算字數不算位元組。
pub(crate) fn sized(what: &str, text: &str, least: usize, most: usize) -> Result<(), String> {
    let count = text.trim().chars().count();
    if (least..=most).contains(&count) {
        Ok(())
    } else if least > 0 && count == 0 {
        Err(format!("請填{what}"))
    } else {
        Err(format!("{what}要 {least} 到 {most} 個字"))
    }
}

pub(crate) fn within<T: PartialOrd + std::fmt::Display>(what: &str, value: T, low: T, high: T) -> Result<(), String> {
    if value >= low && value <= high {
        Ok(())
    } else {
        Err(format!("{what}要在 {low} 到 {high} 之間"))
    }
}
