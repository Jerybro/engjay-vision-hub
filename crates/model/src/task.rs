//! AI 任務：看哪台攝影機、什麼情況算事件、什麼時段要看。

use serde::{Deserialize, Serialize};

use crate::{Severity, sized, within};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// 多邊形，座標是畫面寬高的 0–1 比例。
pub type Zone = Vec<Point>;

choices! {
    Compare {
        AtLeast = "at_least", "至少";
        AtMost = "at_most", "最多";
    }
}

choices! {
    /// 從線的起點看向終點，物體往哪一邊走。
    Direction {
        Any = "any", "兩個方向";
        ToRight = "to_right", "由左往右";
        ToLeft = "to_left", "由右往左";
    }
}

/// 物件規則要成立的條件。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Check {
    /// 區域裡的數量
    Count { compare: Compare, count: u32 },
    /// 區域裡沒有任何目標
    Absent,
    /// 同一個目標待在區域裡太久
    Stay { seconds: u32 },
    /// 走過一條線；每累積 every 次發一次，0 代表只計數不發警報
    Cross {
        from: Point,
        to: Point,
        direction: Direction,
        every: u32,
    },
    /// 目標身上有（或沒有）另一種東西，例如人沒有安全帽
    Pair { other: Vec<String>, present: bool },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Objects {
    pub labels: Vec<String>,
    /// 0–1
    pub confidence: f32,
    /// 目標高度至少佔畫面多少，太小的不算；0–1
    #[serde(default)]
    pub min_height: f64,
    /// 沒畫就是整個畫面
    #[serde(default)]
    pub zones: Vec<Zone>,
    /// 中心點落在這裡的不算
    #[serde(default)]
    pub ignore: Vec<Zone>,
    pub check: Check,
    /// 要持續幾秒
    #[serde(default)]
    pub hold: u32,
    /// 那幾秒裡有百分之幾的畫面成立就算
    #[serde(default = "most")]
    pub share: u32,
}

const fn most() -> u32 {
    80
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Entry {
    /// 先由物件偵測找到，再看後面的步驟
    Objects(Objects),
    /// 固定每幾秒看一次畫面
    Every { seconds: u32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum KeyKind {
    YesNo,
    Number,
    Text,
    Choice { options: Vec<String> },
}

/// 要看圖模型回答的一個欄位。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    pub name: String,
    pub kind: KeyKind,
}

/// 答案要符合什麼才繼續。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Test {
    Always,
    Is { key: String, yes: bool },
    Number { key: String, compare: Compare, value: f64 },
    Equals { key: String, text: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub question: String,
    pub keys: Vec<Key>,
    pub pass: Test,
    /// 這一步成立後，隔幾秒再看下一步
    #[serde(default)]
    pub wait: u32,
}

/// 星期（1–7，星期一是 1）與一天中的分鐘；迄小於等於起代表跨午夜。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    pub days: Vec<u32>,
    pub from: u32,
    pub to: u32,
}

/// 空的代表全天。
pub type Schedule = Vec<Slot>;

/// weekday 1–7，minute 0–1439。
pub fn in_schedule(schedule: &[Slot], weekday: u32, minute: u32) -> bool {
    let yesterday = if weekday == 1 { 7 } else { weekday - 1 };
    schedule.is_empty()
        || schedule.iter().any(|s| {
            if s.from < s.to {
                s.days.contains(&weekday) && (s.from..s.to).contains(&minute)
            } else {
                (s.days.contains(&weekday) && minute >= s.from) || (s.days.contains(&yesterday) && minute < s.to)
            }
        })
}

pub(crate) fn check_schedule(schedule: &[Slot]) -> Result<(), String> {
    within("時段數", schedule.len(), 0, 20)?;
    for slot in schedule {
        within("時段的時間", slot.from.max(slot.to), 0, 1440)?;
        if slot.days.is_empty() || slot.days.iter().any(|d| !(1..=7).contains(d)) {
            return Err("時段要選星期幾".into());
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Task {
    pub name: String,
    pub camera: i64,
    pub active: bool,
    /// 警報類型：登記過的代碼，或自己取的名字
    pub kind: String,
    pub severity: Severity,
    pub entry: Entry,
    #[serde(default)]
    pub steps: Vec<Step>,
    #[serde(default)]
    pub schedule: Schedule,
    /// 兩次警報至少隔幾秒
    pub cooldown: u32,
    /// 存警報影像時，把人的頭部位置打馬賽克
    #[serde(default)]
    pub blur: bool,
}

fn inside(points: &[Point]) -> bool {
    points
        .iter()
        .all(|p| (0.0..=1.0).contains(&p.x) && (0.0..=1.0).contains(&p.y))
}

fn check_zones(zones: &[Zone]) -> Result<(), String> {
    within("區域數", zones.len(), 0, 10)?;
    if zones.iter().all(|z| (3..=20).contains(&z.len()) && inside(z)) {
        Ok(())
    } else {
        Err("每個區域要 3 到 20 個點，而且在畫面內".into())
    }
}

impl Objects {
    fn check(&self) -> Result<(), String> {
        if self.labels.is_empty() {
            return Err("請選要偵測的目標".into());
        }
        within("信心門檻", self.confidence, 0.05, 0.99)?;
        within("最小高度", self.min_height, 0.0, 1.0)?;
        within("持續秒數", self.hold, 0, 600)?;
        within("成立比例", self.share, 1, 100)?;
        check_zones(&self.zones)?;
        check_zones(&self.ignore)?;
        match &self.check {
            Check::Count { count, .. } => within("數量", *count, 0, 1000),
            Check::Absent => Ok(()),
            Check::Stay { seconds } => within("停留秒數", *seconds, 1, 86_400),
            Check::Cross { from, to, every, .. } => {
                within("累積次數", *every, 0, 100_000)?;
                if inside(&[*from, *to]) && (from.x - to.x).hypot(from.y - to.y) > 0.02 {
                    Ok(())
                } else {
                    Err("請在畫面上畫一條線".into())
                }
            }
            Check::Pair { other, .. } if other.is_empty() => Err("請選要搭配的東西".into()),
            Check::Pair { .. } => Ok(()),
        }
    }
}

impl Step {
    fn check(&self) -> Result<(), String> {
        sized("問題", &self.question, 2, 1000)?;
        within("回答欄位數", self.keys.len(), 1, 8)?;
        within("等待秒數", self.wait, 0, 600)?;
        for (i, key) in self.keys.iter().enumerate() {
            sized("欄位名稱", &key.name, 1, 30)?;
            if self.keys.iter().skip(i + 1).any(|k| k.name == key.name) {
                return Err(format!("欄位「{}」重複了", key.name));
            }
            if matches!(&key.kind, KeyKind::Choice { options } if options.len() < 2) {
                return Err(format!("欄位「{}」至少要兩個選項", key.name));
            }
        }
        let kind = |name: &str| self.keys.iter().find(|k| k.name == name).map(|k| &k.kind);
        let fits = match &self.pass {
            Test::Always => true,
            Test::Is { key, .. } => matches!(kind(key), Some(KeyKind::YesNo)),
            Test::Number { key, .. } => matches!(kind(key), Some(KeyKind::Number)),
            Test::Equals { key, text } => match kind(key) {
                Some(KeyKind::Choice { options }) => options.contains(text),
                Some(KeyKind::Text) => true,
                _ => false,
            },
        };
        if fits {
            Ok(())
        } else {
            Err("成立條件和回答欄位對不上".into())
        }
    }
}

impl Task {
    pub fn check(&self) -> Result<(), String> {
        sized("名稱", &self.name, 1, 60)?;
        sized("警報類型", &self.kind, 1, 40)?;
        within("警報間隔", self.cooldown, 5, 86_400)?;
        within("看圖步驟", self.steps.len(), 0, 3)?;
        check_schedule(&self.schedule)?;
        self.steps.iter().try_for_each(Step::check)?;
        match &self.entry {
            Entry::Objects(objects) => objects.check(),
            Entry::Every { .. } if self.blur => {
                Err("每幾秒看圖的任務沒有人形框，頭部打不了馬賽克；請改用物件偵測，或關掉馬賽克".into())
            }
            Entry::Every { seconds } if self.steps.is_empty() => {
                Err(format!("每 {seconds} 秒看一次，要看什麼？請加一個看圖步驟"))
            }
            Entry::Every { seconds } => within("間隔秒數", *seconds, 5, 86_400),
        }
    }
}
