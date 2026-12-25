//! 帳號、登入狀態、程式金鑰、操作紀錄。密碼的雜湊由上層算好再交進來。

use model::{Audit, Key, Role, User};
use rusqlite::{ErrorCode, OptionalExtension, Row, params};

use crate::events::code;
use crate::{Error, Result, Store, hash, random_hex};

const USER: &str = "SELECT id, name, role, sites, active, last_seen FROM users";

fn user(r: &Row<'_>) -> rusqlite::Result<User> {
    Ok(User {
        id: r.get(0)?,
        name: r.get(1)?,
        role: code(r, 2, Role::from_code)?,
        sites: crate::events::json(r, 3)?,
        active: r.get(4)?,
        last_seen: r.get(5)?,
    })
}

fn taken(what: &'static str, name: &str, error: Error) -> Error {
    match error {
        Error::Database(e) if e.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => {
            Error::NameTaken(what, name.to_owned())
        }
        other => other,
    }
}

impl Store {
    pub fn users(&self) -> Result<Vec<User>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached(&format!("{USER} ORDER BY name"))?;
            Ok(query.query_map([], user)?.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn add_user(&self, name: &str, password: &str, role: Role, sites: &[i64]) -> Result<i64> {
        let sites = serde_json::to_string(sites)?;
        let added = self.pool.write(|db| {
            db.execute(
                "INSERT INTO users(name, password, role, sites, active) VALUES(?,?,?,?,1)",
                params![name, password, role.code(), sites],
            )?;
            Ok(db.last_insert_rowid())
        });
        added.map_err(|e| taken("帳號", name, e))
    }

    /// 改權限或停用都會把那個人登出。至少要留一個能用的系統管理者。
    pub fn change_user(&self, id: i64, role: Role, sites: &[i64], active: bool, password: Option<&str>) -> Result<()> {
        let sites = serde_json::to_string(sites)?;
        self.pool.write(|db| {
            let changed = db.execute(
                "UPDATE users SET role=?, sites=?, active=?, password=COALESCE(?, password) WHERE id=?",
                params![role.code(), sites, active, password, id],
            )?;
            if changed == 0 {
                return Err(Error::NoUser);
            }
            let admins: i64 = db.query_row(
                "SELECT COUNT(*) FROM users WHERE role=? AND active=1",
                [Role::Admin.code()],
                |r| r.get(0),
            )?;
            if admins == 0 {
                return Err(Error::LastAdmin);
            }
            db.execute("DELETE FROM sessions WHERE user_id=?", [id])?;
            Ok(())
        })
    }

    pub fn set_password(&self, id: i64, password: &str) -> Result<()> {
        self.pool.write(|db| {
            db.execute("UPDATE users SET password=? WHERE id=?", params![password, id])?;
            db.execute("DELETE FROM sessions WHERE user_id=?", [id])?;
            Ok(())
        })
    }

    /// 能登入的人和他的密碼雜湊。
    pub fn user_password(&self, name: &str) -> Result<Option<(User, String)>> {
        self.pool.read(|db| {
            let sql = "SELECT id, name, role, sites, active, last_seen, password FROM users WHERE name=? AND active=1";
            let mut query = db.prepare_cached(sql)?;
            Ok(query.query_row([name], |r| Ok((user(r)?, r.get(6)?))).optional()?)
        })
    }

    /// 開一個登入狀態，回傳要放進 cookie 的字串；資料庫只留雜湊。
    pub fn open_session(&self, user: i64, until: i64, now: i64) -> Result<String> {
        let token = random_hex::<32>()?;
        self.pool.write(|db| {
            db.execute("DELETE FROM sessions WHERE until<?", [now])?;
            db.execute(
                "INSERT INTO sessions(token_hash, user_id, until) VALUES(?,?,?)",
                params![hash(token.as_bytes()), user, until],
            )?;
            db.execute("UPDATE users SET last_seen=? WHERE id=?", params![now, user])?;
            Ok(())
        })?;
        Ok(token)
    }

    pub fn close_session(&self, token: &str) -> Result<()> {
        self.pool.write(|db| {
            db.execute("DELETE FROM sessions WHERE token_hash=?", [hash(token.as_bytes())])?;
            Ok(())
        })
    }

    pub fn session_user(&self, token: &str, now: i64) -> Result<Option<User>> {
        self.pool.read(|db| {
            let sql =
                format!("{USER} WHERE active=1 AND id=(SELECT user_id FROM sessions WHERE token_hash=? AND until>?)");
            let mut query = db.prepare_cached(&sql)?;
            Ok(query.query_row(params![hash(token.as_bytes()), now], user).optional()?)
        })
    }

    pub fn keys(&self) -> Result<Vec<Key>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached("SELECT id, name, role, created_at, last_used FROM keys ORDER BY id")?;
            let rows = query.query_map([], |r| {
                Ok(Key {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    role: code(r, 2, Role::from_code)?,
                    created_at: r.get(3)?,
                    last_used: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn add_key(&self, name: &str, role: Role, now: i64) -> Result<String> {
        let token = random_hex::<32>()?;
        let added = self.pool.write(|db| {
            db.execute(
                "INSERT INTO keys(name, token_hash, role, created_at) VALUES(?,?,?,?)",
                params![name, hash(token.as_bytes()), role.code(), now],
            )?;
            Ok(())
        });
        added.map(|()| token).map_err(|e| taken("金鑰", name, e))
    }

    pub fn remove_key(&self, id: i64) -> Result<()> {
        self.pool.write(|db| {
            db.execute("DELETE FROM keys WHERE id=?", [id])?;
            Ok(())
        })
    }

    /// 金鑰當成一個看得到全部地點的使用者。最後使用時間一分鐘記一次就夠。
    pub fn key_user(&self, token: &str, now: i64) -> Result<Option<User>> {
        let token = hash(token.as_bytes());
        let found = self.pool.read(|db| {
            let mut query = db.prepare_cached("SELECT id, name, role, last_used FROM keys WHERE token_hash=?")?;
            let found = query.query_row([&token], |r| {
                let name: String = r.get(1)?;
                let role = code(r, 2, Role::from_code)?;
                Ok(User {
                    id: -r.get::<_, i64>(0)?,
                    name: format!("程式：{name}"),
                    role,
                    sites: Vec::new(),
                    active: true,
                    last_seen: r.get(3)?,
                })
            });
            Ok(found.optional()?)
        })?;
        if found
            .as_ref()
            .is_some_and(|u| u.last_seen.is_none_or(|at| now - at > 60))
        {
            self.pool.write(|db| {
                db.execute("UPDATE keys SET last_used=? WHERE token_hash=?", params![now, token])?;
                Ok(())
            })?;
        }
        Ok(found)
    }

    pub fn note(&self, who: &str, what: &str, target: &str, now: i64) -> Result<()> {
        self.pool.write(|db| {
            db.execute(
                "INSERT INTO audit(at, who, what, target) VALUES(?,?,?,?)",
                params![now, who, what, target],
            )?;
            Ok(())
        })
    }

    pub fn audit(&self, before: Option<i64>, limit: usize) -> Result<Vec<Audit>> {
        self.pool.read(|db| {
            let mut query =
                db.prepare_cached("SELECT id, at, who, what, target FROM audit WHERE id<? ORDER BY id DESC LIMIT ?")?;
            let rows = query.query_map(params![before.unwrap_or(i64::MAX), limit as i64], |r| {
                Ok(Audit {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    who: r.get(2)?,
                    what: r.get(3)?,
                    target: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }
}
