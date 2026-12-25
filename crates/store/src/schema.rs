use rusqlite::Transaction;

use crate::{Error, Result};

const VERSION: i64 = 1;
const TABLES: &str = "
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

/// 新資料庫就建表；版本不同就停下，不動資料。
pub fn prepare(db: &Transaction<'_>) -> Result<()> {
    let found: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
    match found {
        VERSION => Ok(()),
        0 => {
            db.execute_batch(TABLES)?;
            db.pragma_update(None, "user_version", VERSION)?;
            Ok(())
        }
        _ => Err(Error::Version { found, wanted: VERSION }),
    }
}
