use model::{Severity, Status, Verdict};
use rusqlite::types::Value;

/// 上一頁最後一筆的（時間, 編號）。
pub type Cursor = (i64, i64);

/// 查詢條件；None 或空的代表不限。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub start: Option<i64>,
    /// 不含
    pub end: Option<i64>,
    /// 每天的 [起, 迄) 小時；迄小於起代表跨午夜
    pub hours: Option<(u32, u32)>,
    pub kinds: Vec<String>,
    pub channels: Vec<String>,
    pub statuses: Vec<Status>,
    pub verdicts: Vec<Verdict>,
    /// 每個詞都要出現
    pub words: Vec<String>,
    /// 只看這些攝影機；None 不限，空的代表一筆都看不到
    pub cameras: Option<Vec<i64>>,
    pub severities: Vec<Severity>,
    pub task: Option<i64>,
    /// 編號大於這個、不大於那個
    pub after_id: Option<i64>,
    pub until_id: Option<i64>,
}

const WORD: &str = r"(e.channel_name LIKE ? ESCAPE '\' OR e.caption LIKE ? ESCAPE '\' OR e.verdict_reason LIKE ? ESCAPE '\'
 OR e.kind LIKE ? ESCAPE '\' OR e.detail LIKE ? ESCAPE '\' OR d.name LIKE ? ESCAPE '\' OR EXISTS(SELECT 1 FROM actions a WHERE a.event_id = e.id
 AND (a.note LIKE ? ESCAPE '\' OR a.who LIKE ? ESCAPE '\')))";

impl Filter {
    /// 組出 WHERE。文字只來自本檔的固定字串，使用者的值全部走參數。
    pub(crate) fn sql(&self) -> (String, Vec<Value>) {
        let mut parts = vec!["1=1".to_owned()];
        let mut values: Vec<Value> = Vec::new();
        for (condition, value) in [
            ("e.happened_at >= ?", self.start),
            ("e.happened_at < ?", self.end),
            ("e.id > ?", self.after_id),
            ("e.id <= ?", self.until_id),
            ("e.task = ?", self.task),
        ] {
            if let Some(at) = value {
                parts.push(condition.to_owned());
                values.push(at.into());
            }
        }
        if let Some(cameras) = &self.cameras {
            parts.push(format!("e.camera IN ({})", vec!["?"; cameras.len()].join(",")));
            values.extend(cameras.iter().map(|c| Value::from(*c)));
        }
        if let Some((first, last)) = self.hours {
            let join = if first < last { "AND" } else { "OR" };
            parts.push(format!(
                "(local_hour(e.happened_at) >= ? {join} local_hour(e.happened_at) < ?)"
            ));
            values.extend([Value::from(first), Value::from(last)]);
        }
        let codes = |items: Vec<&'static str>| items.into_iter().map(str::to_owned).collect::<Vec<_>>();
        for (column, chosen) in [
            ("e.kind", self.kinds.clone()),
            ("e.channel_name", self.channels.clone()),
            ("e.status", codes(self.statuses.iter().map(|s| s.code()).collect())),
            ("e.verdict", codes(self.verdicts.iter().map(|v| v.code()).collect())),
            ("e.severity", codes(self.severities.iter().map(|v| v.code()).collect())),
        ] {
            if !chosen.is_empty() {
                parts.push(format!("{column} IN ({})", vec!["?"; chosen.len()].join(",")));
                values.extend(chosen.into_iter().map(Value::from));
            }
        }
        for word in &self.words {
            let escaped = word.replace('\\', r"\\").replace('%', r"\%").replace('_', r"\_");
            parts.push(WORD.to_owned());
            values.extend(std::iter::repeat_n(
                Value::from(format!("%{escaped}%")),
                WORD.matches('?').count(),
            ));
        }
        (parts.join(" AND "), values)
    }
}
