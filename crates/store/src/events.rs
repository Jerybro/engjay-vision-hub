//! 警報的存取。

use model::{Action, Camera, Draft, Event, Severity, Status, Verdict};
use rusqlite::types::{Type, Value};
use rusqlite::{OptionalExtension, Row, params, params_from_iter};

use crate::{Cursor, Error, Filter, Result, Store};

const COLUMNS: &str = "e.id, d.name, e.kind, e.channel_id, e.channel_name, e.happened_at, e.received_at, e.image,
 e.image_note, e.areas, e.status, e.handled_at, e.verdict, e.verdict_reason, e.caption, e.verdict_model,
 e.camera, e.task, e.severity, e.detail";
const JOINED: &str = "FROM events e JOIN devices d ON d.id = e.device_id";

/// 資料庫裡的代碼換回選項；認不得就是資料壞了，不猜。
pub(crate) fn code<T>(row: &Row<'_>, column: usize, find: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    find(&text).ok_or_else(|| rusqlite::Error::InvalidColumnType(column, text, Type::Text))
}

pub(crate) fn json<T: serde::de::DeserializeOwned>(row: &Row<'_>, column: usize) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    serde_json::from_str(&text).map_err(|e| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(e)))
}

fn read(r: &Row<'_>) -> rusqlite::Result<Event> {
    Ok(Event {
        id: r.get(0)?,
        device: r.get(1)?,
        kind: r.get(2)?,
        channel_id: r.get(3)?,
        channel_name: r.get(4)?,
        happened_at: r.get(5)?,
        received_at: r.get(6)?,
        image: r.get(7)?,
        image_note: r.get(8)?,
        areas: json(r, 9)?,
        status: code(r, 10, Status::from_code)?,
        handled_at: r.get(11)?,
        verdict: code(r, 12, Verdict::from_code)?,
        verdict_reason: r.get(13)?,
        caption: r.get(14)?,
        verdict_model: r.get(15)?,
        camera: r.get(16)?,
        task: r.get(17)?,
        severity: code(r, 18, Severity::from_code)?,
        detail: r.get(19)?,
    })
}

impl Store {
    /// 回傳（編號, 是不是新的）。同一台裝置同一個警報編號只存一次。
    pub fn save_event(&self, device: i64, draft: &Draft, now: i64) -> Result<(i64, bool)> {
        let (image, image_note) = match &draft.image {
            Ok(data) => (Some(self.save_image(data)?), ""),
            Err(reason) => (None, reason.as_str()),
        };
        let areas = serde_json::to_string(&draft.areas)?;
        let camera = self.camera_for(device, &draft.channel_id, draft.task.is_some())?;
        self.pool.write(|db| {
            db.prepare_cached("UPDATE devices SET last_seen=? WHERE id=?")?
                .execute(params![now, device])?;
            let added = db
                .prepare_cached(
                    "INSERT INTO events(device_id, source_id, kind, channel_id, channel_name, happened_at, received_at,
                     image, image_note, areas, status, verdict, camera, task, severity, detail)
                     VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)
                     ON CONFLICT(device_id, source_id) DO NOTHING",
                )?
                .execute(params![
                    device,
                    draft.source_id,
                    draft.kind,
                    draft.channel_id,
                    draft.channel_name,
                    draft.happened_at,
                    now,
                    image,
                    image_note,
                    areas,
                    Status::Open.code(),
                    Verdict::None.code(),
                    camera,
                    draft.task,
                    draft.severity.code(),
                    draft.detail
                ])?;
            let id = db
                .prepare_cached("SELECT id FROM events WHERE device_id=? AND source_id=?")?
                .query_row(params![device, draft.source_id], |r| r.get(0))?;
            Ok((id, added == 1))
        })
    }

    /// 這個通道對應到哪台攝影機。平台自己發的，通道編號就是攝影機編號。
    fn camera_for(&self, device: i64, channel: &str, own: bool) -> Result<Option<i64>> {
        if own || device == self.own_id {
            return Ok(channel.parse().ok());
        }
        let cameras = self.docs::<Camera>()?;
        let matches = |c: &Camera| c.device == Some(device) && c.channel == channel;
        Ok(cameras.into_iter().find(|c| matches(&c.body)).map(|c| c.id))
    }

    /// 攝影機改了對應的通道之後，把還沒歸屬的舊警報補上。
    pub fn adopt_events(&self, camera: i64, device: i64, channel: &str) -> Result<usize> {
        self.pool.write(|db| {
            Ok(db.execute(
                "UPDATE events SET camera=? WHERE camera IS NULL AND device_id=? AND channel_id=?",
                params![camera, device, channel],
            )?)
        })
    }

    /// 新的在前。
    pub fn events(&self, filter: &Filter, limit: usize, before: Option<Cursor>) -> Result<Vec<Event>> {
        let mut all = Vec::new();
        self.each_event(filter, Some(limit), before, |e| all.push(e))?;
        Ok(all)
    }

    /// 照編號由小到大，推送用。
    pub fn next_events(&self, filter: &Filter, limit: usize) -> Result<Vec<Event>> {
        let (clause, mut values) = filter.sql();
        values.push((limit as i64).into());
        let sql = format!("SELECT {COLUMNS} {JOINED} WHERE {clause} ORDER BY e.id LIMIT ?");
        self.pool.read(|db| {
            let mut query = db.prepare_cached(&sql)?;
            let mut rows = query.query(params_from_iter(values))?;
            let mut all = Vec::new();
            while let Some(row) = rows.next()? {
                all.push(read(row)?);
            }
            Ok(all)
        })
    }

    /// 一筆一筆交給 visit，不把整批放進記憶體；報表用。
    pub fn each_event(
        &self,
        filter: &Filter,
        limit: Option<usize>,
        before: Option<Cursor>,
        mut visit: impl FnMut(Event),
    ) -> Result<()> {
        let (mut clause, mut values) = filter.sql();
        if let Some((at, id)) = before {
            clause.push_str(" AND (e.happened_at, e.id) < (?, ?)");
            values.extend([Value::from(at), Value::from(id)]);
        }
        values.push(limit.map_or(-1, |n| n as i64).into()); // -1 是不限筆數
        let sql = format!("SELECT {COLUMNS} {JOINED} WHERE {clause} ORDER BY e.happened_at DESC, e.id DESC LIMIT ?");
        self.pool.read(|db| {
            let mut query = db.prepare_cached(&sql)?;
            let mut rows = query.query(params_from_iter(values))?;
            while let Some(row) = rows.next()? {
                visit(read(row)?);
            }
            Ok(())
        })
    }

    /// 最晚存進來的一筆；裝置可能晚補送，所以看編號，不看發生時間。
    pub fn newest(&self, filter: &Filter) -> Result<Option<Event>> {
        let (clause, values) = filter.sql();
        self.pool.read(|db| {
            let sql = format!("SELECT {COLUMNS} {JOINED} WHERE {clause} ORDER BY e.id DESC LIMIT 1");
            let mut query = db.prepare_cached(&sql)?;
            let mut rows = query.query(params_from_iter(values))?;
            Ok(rows.next()?.map(read).transpose()?)
        })
    }

    /// 每台攝影機還有幾筆未處理。
    pub fn open_by_camera(&self) -> Result<Vec<(i64, i64)>> {
        self.pool.read(|db| {
            let sql = "SELECT camera, COUNT(*) FROM events WHERE status='open' AND camera IS NOT NULL GROUP BY camera";
            let mut query = db.prepare_cached(sql)?;
            Ok(query
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn count(&self, filter: &Filter) -> Result<i64> {
        let (clause, values) = filter.sql();
        self.pool.read(|db| {
            let mut query = db.prepare_cached(&format!("SELECT COUNT(*) {JOINED} WHERE {clause}"))?;
            Ok(query.query_row(params_from_iter(values), |r| r.get(0))?)
        })
    }

    pub fn event(&self, id: i64) -> Result<Event> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached(&format!("SELECT {COLUMNS} {JOINED} WHERE e.id=?"))?;
            query.query_row([id], read).optional()?.ok_or(Error::NoEvent)
        })
    }

    pub fn actions(&self, event: i64) -> Result<Vec<Action>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached(
                "SELECT at, who, old_status, new_status, note FROM actions WHERE event_id=? ORDER BY id",
            )?;
            let rows = query.query_map([event], |r| {
                Ok(Action {
                    at: r.get(0)?,
                    who: r.get(1)?,
                    old_status: code(r, 2, Status::from_code)?,
                    new_status: code(r, 3, Status::from_code)?,
                    note: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn channel_names(&self) -> Result<Vec<String>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached("SELECT DISTINCT channel_name FROM events ORDER BY channel_name")?;
            Ok(query.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// expected 是使用者按下時看到的狀態；別人先改過就擋下，不互相覆蓋。
    pub fn handle(&self, id: i64, expected: Status, new: Status, who: &str, note: &str, now: i64) -> Result<()> {
        let handled_at = (new != Status::Open).then_some(now);
        self.pool.write(|db| {
            let changed = db.execute(
                "UPDATE events SET status=?, handled_at=? WHERE id=? AND status=?",
                params![new.code(), handled_at, id, expected.code()],
            )?;
            if changed == 0 {
                let exists: bool =
                    db.query_row("SELECT EXISTS(SELECT 1 FROM events WHERE id=?)", [id], |r| r.get(0))?;
                return Err(if exists { Error::Changed } else { Error::NoEvent });
            }
            db.execute(
                "INSERT INTO actions(event_id, at, who, old_status, new_status, note) VALUES(?,?,?,?,?,?)",
                params![id, now, who, expected.code(), new.code(), note],
            )?;
            Ok(())
        })
    }

    /// 還沒複核、而且有影像的，新的先做；except 是這一輪先跳過的。
    pub fn next_unverified(&self, except: &[i64]) -> Result<Option<Event>> {
        let id: Option<i64> = self.pool.read(|db| {
            let sql = "SELECT id FROM events WHERE verdict=? AND image IS NOT NULL ORDER BY id DESC LIMIT ?";
            let mut query = db.prepare_cached(sql)?;
            let mut rows = query.query(params![Verdict::None.code(), except.len() as i64 + 1])?;
            while let Some(row) = rows.next()? {
                let id = row.get(0)?;
                if !except.contains(&id) {
                    return Ok(Some(id));
                }
            }
            Ok(None)
        })?;
        id.map(|id| self.event(id)).transpose()
    }

    /// （等著複核的, 複核失敗的）筆數。
    pub fn verify_counts(&self) -> Result<(i64, i64)> {
        self.pool.read(|db| {
            let count = |sql: &str, v: Verdict| db.query_row(sql, [v.code()], |r| r.get(0));
            Ok((
                count(
                    "SELECT COUNT(*) FROM events WHERE verdict=? AND image IS NOT NULL",
                    Verdict::None,
                )?,
                count("SELECT COUNT(*) FROM events WHERE verdict=?", Verdict::Failed)?,
            ))
        })
    }

    pub fn set_verdict(&self, id: i64, verdict: Verdict, reason: &str, caption: &str, model: &str) -> Result<()> {
        self.pool.write(|db| {
            db.execute(
                "UPDATE events SET verdict=?, verdict_reason=?, caption=?, verdict_model=? WHERE id=?",
                params![verdict.code(), reason, caption, model, id],
            )?;
            Ok(())
        })
    }

    pub fn retry_failed(&self) -> Result<usize> {
        self.pool.write(|db| {
            Ok(db.execute(
                "UPDATE events SET verdict=?, verdict_reason='' WHERE verdict=?",
                params![Verdict::None.code(), Verdict::Failed.code()],
            )?)
        })
    }
}
