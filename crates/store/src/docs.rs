//! 設定類資料的存取。整份讀、整份寫；存的時候要帶看到的版本，別人先改過就擋下。

use model::{Doc, DocKind};
use rusqlite::{ErrorCode, OptionalExtension, params};
use serde::Serialize;

use crate::{Error, Result, Store};

#[derive(Clone, Debug, Serialize)]
pub struct Saved<T> {
    pub id: i64,
    pub version: i64,
    /// 最後一次修改
    pub at: i64,
    pub body: T,
}

fn taken(kind: DocKind, name: &str, error: Error) -> Error {
    match error {
        Error::Database(e) if e.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => {
            Error::NameTaken(kind.label(), name.to_owned())
        }
        other => other,
    }
}

impl Store {
    pub fn docs<T: Doc>(&self) -> Result<Vec<Saved<T>>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached("SELECT id, version, at, body FROM docs WHERE kind=? ORDER BY id")?;
            let mut rows = query.query([T::KIND.code()])?;
            let mut all = Vec::new();
            while let Some(r) = rows.next()? {
                let body = serde_json::from_str(&r.get::<_, String>(3)?)?;
                all.push(Saved {
                    id: r.get(0)?,
                    version: r.get(1)?,
                    at: r.get(2)?,
                    body,
                });
            }
            Ok(all)
        })
    }

    pub fn doc<T: Doc>(&self, id: i64) -> Result<Saved<T>> {
        self.pool.read(|db| {
            let found = db
                .prepare_cached("SELECT version, at, body FROM docs WHERE kind=? AND id=?")?
                .query_row(params![T::KIND.code(), id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?))
                })
                .optional()?;
            let (version, at, body) = found.ok_or(Error::NoDoc(T::KIND.label()))?;
            Ok(Saved {
                id,
                version,
                at,
                body: serde_json::from_str(&body)?,
            })
        })
    }

    pub fn add_doc<T: Doc>(&self, body: &T, now: i64) -> Result<i64> {
        body.check().map_err(Error::Unfit)?;
        let text = serde_json::to_string(body)?;
        let name = Some(body.name()).filter(|n| !n.is_empty());
        let added = self.pool.write(|db| {
            db.execute(
                "INSERT INTO docs(kind, name, version, at, body) VALUES(?,?,1,?,?)",
                params![T::KIND.code(), name, now, text],
            )?;
            Ok(db.last_insert_rowid())
        });
        added.map_err(|e| taken(T::KIND, body.name(), e))
    }

    /// version 是修改前看到的版本。
    pub fn save_doc<T: Doc>(&self, id: i64, version: i64, body: &T, now: i64) -> Result<()> {
        body.check().map_err(Error::Unfit)?;
        let text = serde_json::to_string(body)?;
        let name = Some(body.name()).filter(|n| !n.is_empty());
        let changed = self.pool.write(|db| {
            Ok(db.execute(
                "UPDATE docs SET name=?, version=version+1, at=?, body=? WHERE kind=? AND id=? AND version=?",
                params![name, now, text, T::KIND.code(), id, version],
            )?)
        });
        match changed.map_err(|e| taken(T::KIND, body.name(), e))? {
            0 => self.doc::<T>(id).and(Err(Error::Changed)),
            _ => Ok(()),
        }
    }

    /// 讀出來改一改再存；別人同時改就重讀再做一次。
    pub fn change_doc<T: Doc>(&self, id: i64, now: i64, change: impl Fn(&mut T) -> Result<()>) -> Result<Saved<T>> {
        for _ in 0..20 {
            let mut got = self.doc::<T>(id)?;
            change(&mut got.body)?;
            match self.save_doc(id, got.version, &got.body, now) {
                Err(Error::Changed) => {}
                Err(other) => return Err(other),
                Ok(()) => return self.doc(id),
            }
        }
        Err(Error::Changed)
    }

    pub fn remove_doc<T: Doc>(&self, id: i64) -> Result<()> {
        let removed = self
            .pool
            .write(|db| Ok(db.execute("DELETE FROM docs WHERE kind=? AND id=?", params![T::KIND.code(), id])?))?;
        if removed == 0 {
            Err(Error::NoDoc(T::KIND.label()))
        } else {
            Ok(())
        }
    }
}
