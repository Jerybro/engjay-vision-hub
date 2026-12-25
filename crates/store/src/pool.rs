//! 連線池。寫入一律包成交易：成功才提交，出錯全部退回。

use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use chrono::Timelike;
use chrono_tz::Tz;
use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, Transaction, TransactionBehavior};

use crate::Result;

pub struct Pool {
    path: PathBuf,
    zone: Tz,
    idle: Mutex<Vec<Connection>>,
}

impl Pool {
    pub fn new(path: PathBuf, zone: Tz) -> Self {
        Self {
            path,
            zone,
            idle: Mutex::new(Vec::new()),
        }
    }

    fn connect(&self) -> Result<Connection> {
        let db = Connection::open(&self.path)?;
        db.busy_timeout(Duration::from_secs(15))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        let zone = self.zone;
        let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
        db.create_scalar_function(
            "local_hour",
            1,
            flags,
            move |c| Ok(crate::local(zone, c.get(0)?).hour()),
        )?;
        Ok(db)
    }

    fn with<T>(&self, work: impl FnOnce(&mut Connection) -> Result<T>) -> Result<T> {
        let ready = self.idle.lock().unwrap_or_else(PoisonError::into_inner).pop();
        let mut db = ready.map_or_else(|| self.connect(), Ok)?;
        let done = work(&mut db);
        self.idle.lock().unwrap_or_else(PoisonError::into_inner).push(db);
        done
    }

    pub fn read<T>(&self, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        self.with(|db| work(db))
    }

    pub fn write<T>(&self, work: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        self.with(|db| {
            let change = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let done = work(&change)?;
            change.commit()?;
            Ok(done)
        })
    }
}
