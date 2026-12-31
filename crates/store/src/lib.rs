//! 唯一碰資料庫與影像檔的地方。SQL 的值一律用參數帶入。

mod docs;
mod events;
mod filter;
mod notices;
mod people;
mod pool;
mod samples;
mod schema;
mod video;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, TimeZone, Timelike};
use chrono_tz::Tz;
use model::{Device, Pending};
use rusqlite::{ErrorCode, OptionalExtension, params};
use sha2::{Digest, Sha256};

pub use docs::Saved;
pub use filter::{Cursor, Filter};
pub use notices::Notice;
pub use samples::{Label, NewSample, Sample, Wanted};
pub use video::{Crossing, Recording, Scene, SceneFilter};

const OWN: &str = "平台 AI";
const PENDING_KEPT: i64 = 500;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("資料庫讀寫失敗：{0}")]
    Database(#[from] rusqlite::Error),
    #[error("檔案讀寫失敗：{0}")]
    File(#[from] std::io::Error),
    #[error("資料格式損壞：{0}")]
    Json(#[from] serde_json::Error),
    #[error("系統無法產生亂數：{0}")]
    Random(getrandom::Error),
    #[error("資料庫是第 {found} 版，程式要第 {wanted} 版；請用相符的程式版本開啟")]
    Version { found: i64, wanted: i64 },
    #[error("已經有叫「{1}」的{0}")]
    NameTaken(&'static str, String),
    #[error("{0}")]
    Unfit(String),
    #[error("找不到這個{0}")]
    NoDoc(&'static str),
    #[error("找不到這個帳號")]
    NoUser,
    #[error("至少要留一個能用的系統管理者")]
    LastAdmin,
    #[error("找不到這個檔案")]
    NoFile,
    #[error("找不到這筆警報")]
    NoEvent,
    #[error("這筆警報沒有影像")]
    NoImage,
    #[error("剛被別人改過，請看最新內容再決定")]
    Changed,
}

pub type Result<T> = std::result::Result<T, Error>;

pub struct Store {
    folder: PathBuf,
    zone: Tz,
    pool: pool::Pool,
    /// 平台自己偵測到的警報記在這個裝置名下
    own_id: i64,
}

/// 現場時區的某一刻換成時間戳。遇到日光節約跳過的那一小時就往後推。
pub fn stamp(zone: Tz, at: NaiveDateTime) -> i64 {
    let found = zone.from_local_datetime(&at).earliest();
    let later = || zone.from_local_datetime(&(at + chrono::Duration::hours(1))).earliest();
    found
        .or_else(later)
        .map_or_else(|| at.and_utc().timestamp(), |t| t.timestamp())
}

fn local(zone: Tz, at: i64) -> DateTime<Tz> {
    DateTime::from_timestamp(at, 0).unwrap_or_default().with_timezone(&zone)
}

fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// 猜不到也不會撞到的名字。
pub fn random_hex<const N: usize>() -> Result<String> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(Error::Random)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

impl Store {
    pub fn open(folder: &Path, zone: Tz) -> Result<Self> {
        for part in ["images", "recordings", "clips", "scenes", "models", "videos"] {
            fs::create_dir_all(folder.join(part))?;
        }
        let pool = pool::Pool::new(folder.join("hub.db"), zone);
        pool.write(schema::prepare)?;
        let own_id = pool.write(|db| {
            // 接收碼的雜湊是空字串，所以沒有任何接收碼能冒充它
            db.execute(
                "INSERT INTO devices(name, token_hash, created_at) VALUES(?,'',0) ON CONFLICT DO NOTHING",
                [OWN],
            )?;
            Ok(db.query_row("SELECT id FROM devices WHERE token_hash=''", [], |r| r.get(0))?)
        })?;
        Ok(Self {
            folder: folder.to_owned(),
            zone,
            pool,
            own_id,
        })
    }

    pub fn zone(&self) -> Tz {
        self.zone
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn local(&self, at: i64) -> DateTime<Tz> {
        local(self.zone, at)
    }

    /// 某一天 0 點的時間戳。
    pub fn midnight(&self, day: NaiveDate) -> i64 {
        stamp(self.zone, day.and_time(chrono::NaiveTime::MIN))
    }

    /// （日期, 小時），報表分組用。
    pub fn day_hour(&self, at: i64) -> (NaiveDate, usize) {
        let t = self.local(at);
        let day = NaiveDate::from_ymd_opt(t.year(), t.month(), t.day()).unwrap_or_default();
        (day, t.hour() as usize)
    }

    /// 登記裝置，回傳接收碼。接收碼只出現這一次，資料庫只留雜湊。
    pub fn add_device(&self, name: &str, now: i64) -> Result<String> {
        let token = random_hex::<24>()?;
        let done = self.pool.write(|db| {
            db.execute(
                "INSERT INTO devices(name, token_hash, created_at) VALUES(?,?,?)",
                params![name, hash(token.as_bytes()), now],
            )?;
            Ok(())
        });
        match done {
            Err(Error::Database(e)) if e.sqlite_error_code() == Some(ErrorCode::ConstraintViolation) => {
                Err(Error::NameTaken("裝置", name.to_owned()))
            }
            other => other.map(|()| token),
        }
    }

    pub fn device_by_token(&self, token: &str) -> Result<Option<i64>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached("SELECT id FROM devices WHERE token_hash=?")?;
            Ok(query.query_row([hash(token.as_bytes())], |r| r.get(0)).optional()?)
        })
    }

    /// 平台自己。
    pub fn own_device(&self) -> i64 {
        self.own_id
    }

    /// 登記過的裝置，不含平台自己。
    pub fn devices(&self) -> Result<Vec<Device>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached(
                "SELECT d.id, d.name, d.last_seen, (SELECT COUNT(*) FROM events WHERE device_id=d.id),
                 (SELECT COUNT(*) FROM pending WHERE device_id=d.id) FROM devices d WHERE d.token_hash<>'' ORDER BY d.name",
            )?;
            let rows = query.query_map([], |r| {
                Ok(Device {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    last_seen: r.get(2)?,
                    events: r.get(3)?,
                    pending: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn save_pending(&self, device: i64, reasons: &[String], raw: &str, now: i64) -> Result<()> {
        let reasons = serde_json::to_string(reasons)?;
        self.pool.write(|db| {
            db.execute("UPDATE devices SET last_seen=? WHERE id=?", params![now, device])?;
            db.execute(
                "INSERT INTO pending(device_id, at, reasons, raw) VALUES(?,?,?,?)",
                params![device, now, reasons, raw],
            )?;
            db.execute(
                "DELETE FROM pending WHERE device_id=?1 AND id NOT IN
                 (SELECT id FROM pending WHERE device_id=?1 ORDER BY id DESC LIMIT ?2)",
                params![device, PENDING_KEPT],
            )?;
            Ok(())
        })
    }

    pub fn pending(&self, limit: usize) -> Result<Vec<Pending>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached(
                "SELECT p.id, d.name, p.at, p.reasons, p.raw FROM pending p JOIN devices d ON d.id=p.device_id
                 ORDER BY p.id DESC LIMIT ?",
            )?;
            let mut rows = query.query([limit as i64])?;
            let mut all = Vec::new();
            while let Some(r) = rows.next()? {
                let reasons = serde_json::from_str(&r.get::<_, String>(3)?)?;
                all.push(Pending {
                    id: r.get(0)?,
                    device: r.get(1)?,
                    at: r.get(2)?,
                    reasons,
                    raw: r.get(4)?,
                });
            }
            Ok(all)
        })
    }

    /// 存影像，檔名就是內容的雜湊；同一張圖只存一份。
    pub fn save_image(&self, data: &[u8]) -> Result<String> {
        let kind = if data.starts_with(b"\x89PNG") { "png" } else { "jpg" };
        let name = format!("{}.{kind}", hash(data));
        let path = self.image_file(&name);
        if !path.exists() {
            if let Some(folder) = path.parent() {
                fs::create_dir_all(folder)?;
            }
            let part = path.with_extension(format!("{}.part", random_hex::<4>()?));
            {
                let mut file = fs::File::create(&part)?;
                file.write_all(data)?;
                file.sync_all()?; // 回覆「收到了」之後斷電，影像也要在
            }
            fs::rename(&part, &path)?;
        }
        Ok(name)
    }

    pub fn image_file(&self, name: &str) -> PathBuf {
        self.folder
            .join("images")
            .join(name.get(..2).unwrap_or("xx"))
            .join(name)
    }

    pub fn image_path(&self, event: i64) -> Result<PathBuf> {
        let name = self.event(event)?.image.ok_or(Error::NoImage)?;
        let path = self.image_file(&name);
        if path.is_file() { Ok(path) } else { Err(Error::NoImage) }
    }
}
