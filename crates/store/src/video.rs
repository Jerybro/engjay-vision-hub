//! 錄影、畫面描述、過線計數，以及資料夾裡的檔案。

use std::path::PathBuf;

use rusqlite::{OptionalExtension, params, params_from_iter, types::Value};
use serde::Serialize;

use crate::{Error, Result, Store};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Recording {
    pub id: i64,
    pub camera: i64,
    pub start: i64,
    pub end: i64,
    #[serde(skip)]
    pub file: String,
    pub bytes: i64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Scene {
    pub id: i64,
    pub camera: i64,
    pub at: i64,
    pub caption: String,
    #[serde(skip)]
    pub image: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Crossing {
    pub task: i64,
    pub camera: i64,
    pub hour: i64,
    pub to_right: i64,
    pub to_left: i64,
}

/// 查畫面描述的條件。
#[derive(Clone, Debug, Default)]
pub struct SceneFilter {
    pub cameras: Vec<i64>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub words: Vec<String>,
}

impl SceneFilter {
    fn sql(&self) -> (String, Vec<Value>) {
        let marks = vec!["?"; self.cameras.len()].join(",");
        let mut sql = format!("camera IN ({marks})");
        let mut values: Vec<Value> = self.cameras.iter().map(|c| Value::from(*c)).collect();
        for (condition, value) in [(" AND at >= ?", self.start), (" AND at < ?", self.end)] {
            if let Some(at) = value {
                sql.push_str(condition);
                values.push(at.into());
            }
        }
        for word in &self.words {
            sql.push_str(" AND instr(lower(caption), lower(?)) > 0");
            values.push(word.clone().into());
        }
        (sql, values)
    }
}

fn recording(r: &rusqlite::Row<'_>) -> rusqlite::Result<Recording> {
    Ok(Recording {
        id: r.get(0)?,
        camera: r.get(1)?,
        start: r.get(2)?,
        end: r.get(3)?,
        file: r.get(4)?,
        bytes: r.get(5)?,
    })
}

fn scene(r: &rusqlite::Row<'_>) -> rusqlite::Result<Scene> {
    Ok(Scene {
        id: r.get(0)?,
        camera: r.get(1)?,
        at: r.get(2)?,
        caption: r.get(3)?,
        image: r.get(4)?,
    })
}

impl Store {
    /// 錄影檔的位置。file 是「攝影機/檔名」。
    pub fn recording_file(&self, file: &str) -> PathBuf {
        self.folder.join("recordings").join(file)
    }

    /// 已經登記過的檔案不會再登記一次。
    pub fn add_recording(&self, camera: i64, start: i64, end: i64, file: &str, bytes: i64) -> Result<()> {
        self.pool.write(|db| {
            db.execute(
                "INSERT INTO recordings(camera, start, end, file, bytes) VALUES(?,?,?,?,?) ON CONFLICT(file) DO NOTHING",
                params![camera, start, end, file, bytes],
            )?;
            Ok(())
        })
    }

    /// 和 [from, to) 有重疊的，舊的在前。
    pub fn recordings(&self, camera: i64, from: i64, to: i64) -> Result<Vec<Recording>> {
        self.pool.read(|db| {
            let sql = "SELECT id, camera, start, end, file, bytes FROM recordings WHERE camera=? AND start<? AND end>? ORDER BY start";
            let mut query = db.prepare_cached(sql)?;
            Ok(query.query_map(params![camera, to, from], recording)?.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn recording(&self, id: i64) -> Result<Recording> {
        self.pool.read(|db| {
            let sql = "SELECT id, camera, start, end, file, bytes FROM recordings WHERE id=?";
            db.prepare_cached(sql)?
                .query_row([id], recording)
                .optional()?
                .ok_or(Error::NoFile)
        })
    }

    pub fn recording_bytes(&self) -> Result<i64> {
        self.pool
            .read(|db| Ok(db.query_row("SELECT COALESCE(SUM(bytes), 0) FROM recordings", [], |r| r.get(0))?))
    }

    /// 還有錄影，但攝影機已經刪掉的。
    pub fn removed_cameras(&self) -> Result<Vec<i64>> {
        self.pool.read(|db| {
            let sql =
                "SELECT DISTINCT camera FROM recordings WHERE camera NOT IN (SELECT id FROM docs WHERE kind='cameras')";
            let mut query = db.prepare_cached(sql)?;
            Ok(query.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?)
        })
    }

    /// 刪掉 before 之前結束的錄影；camera 不指定就是全部、最舊的先刪。回傳刪了幾段。
    pub fn drop_recordings(&self, camera: Option<i64>, before: i64, limit: usize) -> Result<usize> {
        let old: Vec<Recording> = self.pool.read(|db| {
            let sql =
                "SELECT id, camera, start, end, file, bytes FROM recordings WHERE end<?1 AND (?2 IS NULL OR camera=?2)
                       ORDER BY end LIMIT ?3";
            let mut query = db.prepare_cached(sql)?;
            Ok(query
                .query_map(params![before, camera, limit as i64], recording)?
                .collect::<rusqlite::Result<_>>()?)
        })?;
        let mut count = 0;
        for r in old {
            // 檔案正在被播放時刪不掉，留著紀錄，下一輪再刪
            match std::fs::remove_file(self.recording_file(&r.file)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => continue,
                _ => {}
            }
            self.pool
                .write(|db| Ok(db.execute("DELETE FROM recordings WHERE id=?", [r.id])?))?;
            count += 1;
        }
        Ok(count)
    }

    pub fn add_scene(
        &self,
        camera: i64,
        at: i64,
        image: &[u8],
        caption: &str,
        model: &str,
        meaning: Option<&[f32]>,
    ) -> Result<i64> {
        // 畫面會定期清掉，所以和警報影像分開放，刪的時候不會誤刪到別人在用的
        let name = format!("{camera}-{at}-{}.jpg", crate::random_hex::<4>()?);
        std::fs::write(self.scene_file(&name), image)?;
        let meaning: Option<Vec<u8>> = meaning.map(|m| m.iter().flat_map(|v| v.to_le_bytes()).collect());
        self.pool.write(|db| {
            db.execute(
                "INSERT INTO scenes(camera, at, image, caption, model, meaning) VALUES(?,?,?,?,?,?)",
                params![camera, at, name, caption, model, meaning],
            )?;
            Ok(db.last_insert_rowid())
        })
    }

    pub fn scenes(&self, filter: &SceneFilter, limit: usize) -> Result<Vec<Scene>> {
        let (clause, mut values) = filter.sql();
        values.push((limit as i64).into());
        self.pool.read(|db| {
            let sql =
                format!("SELECT id, camera, at, caption, image FROM scenes WHERE {clause} ORDER BY at DESC LIMIT ?");
            let mut query = db.prepare_cached(&sql)?;
            Ok(query
                .query_map(params_from_iter(values), scene)?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// 意思最接近的，附相似度（-1 到 1）。長度不同的向量（換過模型）跳過。
    pub fn scenes_like(&self, filter: &SceneFilter, meaning: &[f32], limit: usize) -> Result<Vec<(Scene, f32)>> {
        let (clause, values) = filter.sql();
        self.pool.read(|db| {
            let sql = format!(
                "SELECT id, camera, at, caption, image, meaning FROM scenes WHERE meaning IS NOT NULL AND {clause}"
            );
            let mut query = db.prepare_cached(&sql)?;
            let mut rows = query.query(params_from_iter(values))?;
            let mut best: Vec<(Scene, f32)> = Vec::new();
            while let Some(r) = rows.next()? {
                let bytes = r.get_ref(5)?.as_blob().unwrap_or_default();
                if bytes.len() != meaning.len() * 4 {
                    continue;
                }
                let theirs = bytes.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c));
                let (mut dot, mut a, mut b) = (0.0, 0.0, 0.0);
                for (x, y) in meaning.iter().zip(theirs) {
                    dot += x * y;
                    a += x * x;
                    b += y * y;
                }
                let like = if a > 0.0 && b > 0.0 { dot / (a * b).sqrt() } else { 0.0 };
                if best.len() < limit || best.last().is_some_and(|(_, worst)| like > *worst) {
                    let place = best.partition_point(|(_, other)| *other >= like);
                    best.insert(place, (scene(r)?, like));
                    best.truncate(limit);
                }
            }
            Ok(best)
        })
    }

    pub fn scene(&self, id: i64) -> Result<Scene> {
        self.pool.read(|db| {
            let sql = "SELECT id, camera, at, caption, image FROM scenes WHERE id=?";
            db.prepare_cached(sql)?
                .query_row([id], scene)
                .optional()?
                .ok_or(Error::NoFile)
        })
    }

    pub fn scene_file(&self, name: &str) -> PathBuf {
        self.folder.join("scenes").join(name)
    }

    /// 這個檔有沒有登記成錄影。
    pub fn has_recording(&self, file: &str) -> Result<bool> {
        self.pool.read(|db| {
            let sql = "SELECT EXISTS(SELECT 1 FROM recordings WHERE file=?)";
            Ok(db.prepare_cached(sql)?.query_row([file], |r| r.get(0))?)
        })
    }

    /// 刪掉 before 之前的畫面描述和它的影像，一次最多 limit 筆。
    pub fn drop_scenes(&self, before: i64, limit: usize) -> Result<usize> {
        let old: Vec<(i64, String)> = self.pool.read(|db| {
            let mut query = db.prepare_cached("SELECT id, image FROM scenes WHERE at<? ORDER BY at LIMIT ?")?;
            Ok(query
                .query_map(params![before, limit as i64], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?)
        })?;
        for (id, image) in &old {
            match std::fs::remove_file(self.scene_file(image)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
            self.pool
                .write(|db| Ok(db.execute("DELETE FROM scenes WHERE id=?", [id])?))?;
        }
        Ok(old.len())
    }

    pub fn add_crossings(&self, task: i64, camera: i64, at: i64, to_right: u32, to_left: u32) -> Result<()> {
        self.pool.write(|db| {
            db.execute(
                "INSERT INTO crossings(task, camera, hour, to_right, to_left) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(task, hour)
                 DO UPDATE SET to_right=to_right+?4, to_left=to_left+?5",
                params![task, camera, at - at.rem_euclid(3600), to_right, to_left],
            )?;
            Ok(())
        })
    }

    pub fn crossings(&self, from: i64, to: i64) -> Result<Vec<Crossing>> {
        self.pool.read(|db| {
            let sql =
                "SELECT task, camera, hour, to_right, to_left FROM crossings WHERE hour>=? AND hour<? ORDER BY hour";
            let mut query = db.prepare_cached(sql)?;
            let rows = query.query_map([from, to], |r| {
                Ok(Crossing {
                    task: r.get(0)?,
                    camera: r.get(1)?,
                    hour: r.get(2)?,
                    to_right: r.get(3)?,
                    to_left: r.get(4)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn set_mark(&self, name: &str, value: i64) -> Result<()> {
        self.pool.write(|db| {
            db.execute(
                "INSERT INTO marks(name, value) VALUES(?1, ?2) ON CONFLICT(name) DO UPDATE SET value=?2",
                params![name, value],
            )?;
            Ok(())
        })
    }

    /// 記住的數字，例如「通知處理到第幾筆」。
    pub fn mark(&self, name: &str) -> Result<Option<i64>> {
        self.pool.read(|db| {
            Ok(db
                .query_row("SELECT value FROM marks WHERE name=?", [name], |r| r.get(0))
                .optional()?)
        })
    }
}
