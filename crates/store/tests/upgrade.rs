//! 舊版的資料夾要開得起來。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use chrono_tz::Asia::Taipei;
use store::{Filter, Store};

/// 照抄 f88e58a 的 crates/store/src/schema.rs
const FIRST_VERSION: &str = "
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

#[test]
fn data_from_the_first_version_still_opens() {
    let folder = tempfile::tempdir().unwrap();
    let db = rusqlite::Connection::open(folder.path().join("hub.db")).unwrap();
    db.execute_batch(FIRST_VERSION).unwrap();
    db.execute_batch(
        "INSERT INTO devices(id, name, token_hash, created_at) VALUES(1, '一號機', 'x', 0);
         INSERT INTO events(device_id, source_id, kind, channel_id, channel_name, happened_at, received_at, image_note, areas, status, verdict)
         VALUES(1, 'a', 'FireDetection', '1', '鍋爐區', 1000, 1000, '', '[]', 'open', 'none');
         PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(db);
    let store = Store::open(folder.path(), Taipei);
    let count = store
        .map(|s| s.count(&Filter::default()).unwrap())
        .map_err(|e| e.to_string());
    assert_eq!(count, Ok(1), "舊資料要讀得到");
}
