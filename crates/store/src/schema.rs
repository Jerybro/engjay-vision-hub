use rusqlite::Transaction;

use crate::{Error, Result};

/// 每一版比前一版多了什麼。只能往後加一段，不能改已經發出去的；新資料庫也是從第一段走到最後，所以升級上來的和新建的一定一樣。
const STEPS: [&str; 2] = [FIRST, PLATFORM];
const FIRST: &str = "
CREATE TABLE devices(id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, token_hash TEXT NOT NULL UNIQUE,
  created_at INTEGER NOT NULL, last_seen INTEGER);
CREATE TABLE events(id INTEGER PRIMARY KEY, device_id INTEGER NOT NULL REFERENCES devices(id), source_id TEXT NOT NULL,
  kind TEXT NOT NULL, channel_id TEXT NOT NULL, channel_name TEXT NOT NULL,
  happened_at INTEGER NOT NULL, received_at INTEGER NOT NULL, image TEXT, image_note TEXT NOT NULL, areas TEXT NOT NULL,
  status TEXT NOT NULL, handled_at INTEGER, verdict TEXT NOT NULL, verdict_reason TEXT NOT NULL DEFAULT '',
  caption TEXT NOT NULL DEFAULT '', verdict_model TEXT NOT NULL DEFAULT '', UNIQUE(device_id, source_id));
CREATE INDEX events_time ON events(happened_at, id);
CREATE INDEX events_verdict ON events(verdict, id);
CREATE TABLE actions(id INTEGER PRIMARY KEY, event_id INTEGER NOT NULL REFERENCES events(id), at INTEGER NOT NULL,
  who TEXT NOT NULL, old_status TEXT NOT NULL, new_status TEXT NOT NULL, note TEXT NOT NULL);
CREATE INDEX actions_event ON actions(event_id);
CREATE TABLE pending(id INTEGER PRIMARY KEY, device_id INTEGER NOT NULL REFERENCES devices(id), at INTEGER NOT NULL,
  reasons TEXT NOT NULL, raw TEXT NOT NULL);
";
const PLATFORM: &str = "
ALTER TABLE events ADD COLUMN camera INTEGER;
ALTER TABLE events ADD COLUMN task INTEGER;
ALTER TABLE events ADD COLUMN severity TEXT NOT NULL DEFAULT 'medium';
ALTER TABLE events ADD COLUMN detail TEXT NOT NULL DEFAULT '';
CREATE INDEX events_camera ON events(camera, happened_at);
CREATE TABLE docs(id INTEGER PRIMARY KEY AUTOINCREMENT, kind TEXT NOT NULL, name TEXT, version INTEGER NOT NULL, at INTEGER NOT NULL,
  body TEXT NOT NULL, UNIQUE(kind, name));
CREATE TABLE users(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE, password TEXT NOT NULL, role TEXT NOT NULL,
  sites TEXT NOT NULL, active INTEGER NOT NULL, last_seen INTEGER);
CREATE TABLE sessions(token_hash TEXT PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  until INTEGER NOT NULL);
CREATE TABLE keys(id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL UNIQUE, token_hash TEXT NOT NULL UNIQUE, role TEXT NOT NULL,
  created_at INTEGER NOT NULL, last_used INTEGER);
CREATE TABLE audit(id INTEGER PRIMARY KEY, at INTEGER NOT NULL, who TEXT NOT NULL, what TEXT NOT NULL, target TEXT NOT NULL);
CREATE TABLE recordings(id INTEGER PRIMARY KEY, camera INTEGER NOT NULL, start INTEGER NOT NULL, end INTEGER NOT NULL,
  file TEXT NOT NULL UNIQUE, bytes INTEGER NOT NULL);
CREATE INDEX recordings_time ON recordings(camera, start);
CREATE TABLE notices(id INTEGER PRIMARY KEY, channel INTEGER NOT NULL, event_id INTEGER NOT NULL REFERENCES events(id),
  at INTEGER NOT NULL, state TEXT NOT NULL, tries INTEGER NOT NULL DEFAULT 0, note TEXT NOT NULL DEFAULT '',
  UNIQUE(channel, event_id));
CREATE INDEX notices_state ON notices(state, at);
CREATE TABLE scenes(id INTEGER PRIMARY KEY, camera INTEGER NOT NULL, at INTEGER NOT NULL, image TEXT NOT NULL,
  caption TEXT NOT NULL, model TEXT NOT NULL, meaning BLOB);
CREATE INDEX scenes_time ON scenes(camera, at);
CREATE TABLE samples(id INTEGER PRIMARY KEY, dataset INTEGER NOT NULL, image TEXT NOT NULL, width INTEGER NOT NULL,
  height INTEGER NOT NULL, state TEXT NOT NULL, boxes TEXT NOT NULL, who TEXT NOT NULL, at INTEGER NOT NULL,
  quality TEXT NOT NULL DEFAULT '', UNIQUE(dataset, image));
CREATE TABLE crossings(task INTEGER NOT NULL, camera INTEGER NOT NULL, hour INTEGER NOT NULL, to_right INTEGER NOT NULL,
  to_left INTEGER NOT NULL, PRIMARY KEY(task, hour));
CREATE TABLE marks(name TEXT PRIMARY KEY, value INTEGER NOT NULL);
";

/// 舊的資料庫補到最新；比程式還新的就停下，不動資料。
pub fn prepare(db: &Transaction<'_>) -> Result<()> {
    let found: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let wanted = STEPS.len() as i64;
    let missing = usize::try_from(found).ok().and_then(|done| STEPS.get(done..));
    let Some(missing) = missing else {
        return Err(Error::Version { found, wanted });
    };
    for step in missing {
        db.execute_batch(step)?;
    }
    if found == 1 {
        grade(db)?;
    }
    if !missing.is_empty() {
        db.pragma_update(None, "user_version", wanted)?;
    }
    Ok(())
}

/// 第一版沒有記嚴重程度，照警報類型補上。
fn grade(db: &Transaction<'_>) -> Result<()> {
    let kinds: Vec<String> = db
        .prepare("SELECT DISTINCT kind FROM events")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for kind in kinds {
        let severity = model::kinds::severity(&kind).code();
        db.execute("UPDATE events SET severity=? WHERE kind=?", [severity, &kind])?;
    }
    Ok(())
}
