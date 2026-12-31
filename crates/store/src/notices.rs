//! 要送的通知。先存下來再送，所以重開或斷線都不會漏。

use model::Event;
use rusqlite::params;
use serde::Serialize;

use crate::{Filter, Result, Store};

const TRIES: i64 = 5;

#[derive(Clone, Debug, Serialize)]
pub struct Notice {
    pub id: i64,
    pub channel: i64,
    pub event: i64,
    pub at: i64,
    /// waiting 等著送、sent 送到了、skipped 不用送、failed 送不出去
    pub state: String,
    pub tries: i64,
    pub note: String,
}

fn notice(r: &rusqlite::Row<'_>) -> rusqlite::Result<Notice> {
    Ok(Notice {
        id: r.get(0)?,
        channel: r.get(1)?,
        event: r.get(2)?,
        at: r.get(3)?,
        state: r.get(4)?,
        tries: r.get(5)?,
        note: r.get(6)?,
    })
}

const COLUMNS: &str = "SELECT id, channel, event_id, at, state, tries, note FROM notices";

impl Store {
    /// 把上次之後的新警報交給 pick 決定送給哪些通知，存好才往前記。第一次啟用不回頭送舊的。
    pub fn queue_notices(&self, now: i64, pick: impl Fn(&Event) -> Vec<i64>) -> Result<usize> {
        let newest: i64 = self
            .pool
            .read(|db| Ok(db.query_row("SELECT COALESCE(MAX(id), 0) FROM events", [], |r| r.get(0))?))?;
        let from = self.mark("notified")?.unwrap_or(newest);
        let mut waiting = Vec::new();
        let new = Filter {
            after_id: Some(from),
            until_id: Some(newest),
            ..Filter::default()
        };
        self.each_event(&new, None, None, |e| {
            waiting.extend(pick(&e).into_iter().map(|c| (c, e.id)))
        })?;
        self.pool.write(|db| {
            for (channel, event) in &waiting {
                db.execute(
                    "INSERT INTO notices(channel, event_id, at, state) VALUES(?,?,?,'waiting') ON CONFLICT DO NOTHING",
                    params![channel, event, now],
                )?;
            }
            db.execute(
                "INSERT INTO marks(name, value) VALUES('notified', ?1) ON CONFLICT(name) DO UPDATE SET value=?1",
                [newest],
            )?;
            Ok(())
        })?;
        Ok(waiting.len())
    }

    /// 哪些通知還有東西等著送。
    pub fn waiting_channels(&self) -> Result<Vec<i64>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached("SELECT DISTINCT channel FROM notices WHERE state='waiting'")?;
            Ok(query.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn waiting_notices(&self, channel: i64) -> Result<Vec<Notice>> {
        self.pool.read(|db| {
            let sql = format!("{COLUMNS} WHERE state='waiting' AND channel=? ORDER BY id LIMIT 200");
            let mut query = db.prepare_cached(&sql)?;
            Ok(query.query_map([channel], notice)?.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn notices(&self, limit: usize) -> Result<Vec<Notice>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached(&format!("{COLUMNS} ORDER BY id DESC LIMIT ?"))?;
            Ok(query
                .query_map([limit as i64], notice)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn close_notice(&self, id: i64, state: &'static str, note: &str) -> Result<()> {
        self.pool.write(|db| {
            db.execute(
                "UPDATE notices SET state=?, note=? WHERE id=?",
                params![state, note, id],
            )?;
            Ok(())
        })
    }

    /// 這次沒送成；試滿 5 次就不再送。
    pub fn retry_notice(&self, id: i64, note: &str) -> Result<()> {
        self.pool.write(|db| {
            db.execute(
                "UPDATE notices SET tries=tries+1, note=?, state=CASE WHEN tries+1>=? THEN 'failed' ELSE 'waiting' END WHERE id=?",
                params![note, TRIES, id],
            )?;
            Ok(())
        })
    }

    /// 同一個通知、同一台攝影機、同一種警報，since 之後送過沒有。
    pub fn told_since(&self, channel: i64, event: &Event, since: i64) -> Result<bool> {
        self.pool.read(|db| {
            let sql = "SELECT EXISTS(SELECT 1 FROM notices n JOIN events e ON e.id=n.event_id WHERE n.channel=? AND n.state='sent'
                       AND e.id<>? AND e.kind=? AND e.channel_name=? AND e.happened_at>?)";
            let values = params![channel, event.id, event.kind, event.channel_name, since];
            Ok(db.prepare_cached(sql)?.query_row(values, |r| r.get(0))?)
        })
    }
}
