use serde::{Deserialize, Serialize};

/// 一組固定選項：代碼（存檔與 API 用）和中文名只寫在這裡一次。
macro_rules! choices {
    ($(#[$doc:meta])* $name:ident { $($(#[$note:meta])* $item:ident = $code:literal, $label:literal;)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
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

choices! {
    /// 人的判斷。只有人能改。
    Status {
        Open = "open", "未處理";
        Confirmed = "confirmed", "屬實";
        FalseAlarm = "false_alarm", "誤報";
        Ignored = "ignored", "不關注";
    }
}

choices! {
    /// AI 複核的結果。只供參考，不會改到人的判斷。
    Verdict {
        None = "none", "未複核";
        Supported = "supported", "同意";
        Rejected = "rejected", "不同意";
        Unsure = "unsure", "看不出來";
        Failed = "failed", "複核失敗";
    }
}

/// 從外部資料讀到的一個值。沒有「確定」就拿不到值，所以不可能把有疑問的值當真。
#[derive(Clone, Debug, PartialEq)]
pub enum Reading<T> {
    Sure { value: T, source: String },
    Missing { reason: String },
    Doubt { source: String, reason: String },
}

/// 框，座標是畫面寬高的 0–1 比例。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 已經讀懂、可以存檔的警報。
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub source_id: String,
    pub kind: String,
    pub channel_id: String,
    pub channel_name: String,
    pub happened_at: i64,
    /// 影像內容，或沒有影像的原因
    pub image: Result<Vec<u8>, String>,
    pub areas: Vec<Area>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Action {
    pub at: i64,
    pub who: String,
    pub old_status: Status,
    pub new_status: Status,
    pub note: String,
}

#[derive(Clone, Debug)]
pub struct Event {
    pub id: i64,
    pub device: String,
    pub kind: String,
    pub channel_id: String,
    pub channel_name: String,
    pub happened_at: i64,
    pub received_at: i64,
    pub image: Option<String>,
    pub image_note: String,
    pub areas: Vec<Area>,
    pub status: Status,
    pub handled_at: Option<i64>,
    pub verdict: Verdict,
    pub verdict_reason: String,
    pub caption: String,
    pub verdict_model: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Device {
    pub id: i64,
    pub name: String,
    pub last_seen: Option<i64>,
    pub events: i64,
    pub pending: i64,
}

/// 讀不懂的上報，等人看過再決定怎麼支援。
#[derive(Clone, Debug, Serialize)]
pub struct Pending {
    pub id: i64,
    pub device: String,
    pub at: i64,
    pub reasons: Vec<String>,
    pub raw: String,
}
