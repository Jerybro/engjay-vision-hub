//! 把一句話變成查詢條件，例如「昨天晚上倉庫沒戴安全帽，還沒處理的」。
//!
//! 只做比對，不用 AI，所以同一句話永遠得到同一個結果；`understood` 列出怎麼理解，讓使用者看得到。

mod time;
mod words;

use chrono::{DateTime, NaiveDate};
use chrono_tz::Tz;
use regex::{Captures, Regex};
use store::Filter;

pub struct Query {
    pub filter: Filter,
    pub understood: Vec<String>,
}

/// 還沒看懂的字，和目前累積的條件。看懂一段就從 rest 拿掉。
struct Reader {
    rest: String,
    now: DateTime<Tz>,
    filter: Filter,
    notes: Vec<String>,
    /// 時間條件剛好是某一天時記下來，跨夜時段要用
    day: Option<NaiveDate>,
    day_note: Option<String>,
}

pub fn parse(text: &str, now: i64, zone: Tz, channels: &[String]) -> Query {
    let mut reader = Reader {
        rest: words::traditional(text),
        now: DateTime::from_timestamp(now, 0)
            .unwrap_or_default()
            .with_timezone(&zone),
        filter: Filter::default(),
        notes: Vec::new(),
        day: None,
        day_note: None,
    };
    reader.channels(channels);
    reader.choices();
    reader.days();
    reader.clock();
    reader.notes.extend(reader.day_note.take());
    reader.leftovers();
    Query {
        filter: reader.filter,
        understood: reader.notes,
    }
}

impl Reader {
    /// 找到就從剩下的字拿掉，換成空白以免前後的字黏成新詞。
    fn take(&mut self, pattern: &Regex) -> Option<Vec<String>> {
        self.take_if(pattern, |_, _| true)
    }

    fn take_if(&mut self, pattern: &Regex, fits: impl Fn(&str, &Captures<'_>) -> bool) -> Option<Vec<String>> {
        let found = pattern.captures_iter(&self.rest).find(|c| fits(&self.rest, c))?;
        let groups = found
            .iter()
            .map(|g| g.map_or_else(String::new, |m| m.as_str().trim().to_owned()))
            .collect();
        let span = found.get(0)?.range();
        self.rest.replace_range(span, " ");
        Some(groups)
    }
}
