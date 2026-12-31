//! 資料集裡的影像與標註。

use model::Area;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::events::json;
use crate::{Error, Result, Store};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub class: String,
    #[serde(flatten)]
    pub area: Area,
}

#[derive(Clone, Debug, Serialize)]
pub struct Sample {
    pub id: i64,
    pub dataset: i64,
    #[serde(skip)]
    pub image: String,
    pub width: u32,
    pub height: u32,
    /// new 還沒標、labeled 標好待審、approved 通過、rejected 退回
    pub state: String,
    pub boxes: Vec<Label>,
    pub who: String,
    pub at: i64,
    /// 畫面看不清楚的原因；清楚的是空白
    pub quality: String,
}

/// 要收進資料集的一張。
pub struct NewSample<'a> {
    pub data: &'a [u8],
    pub size: (u32, u32),
    pub quality: &'a str,
    /// 別處標好帶進來的框；有的話直接等審核
    pub boxes: &'a [Label],
}

/// 空白的條件代表不限。
#[derive(Clone, Debug, Default)]
pub struct Wanted {
    pub state: String,
    pub class: String,
    /// 只看看不清楚的
    pub unclear: bool,
}

const COLUMNS: &str = "SELECT id, dataset, image, width, height, state, boxes, who, at, quality FROM samples";

fn sample(r: &rusqlite::Row<'_>) -> rusqlite::Result<Sample> {
    Ok(Sample {
        id: r.get(0)?,
        dataset: r.get(1)?,
        image: r.get(2)?,
        width: r.get(3)?,
        height: r.get(4)?,
        state: r.get(5)?,
        boxes: json(r, 6)?,
        who: r.get(7)?,
        at: r.get(8)?,
        quality: r.get(9)?,
    })
}

impl Store {
    /// 同一張圖在同一個資料集只收一次；回傳是不是新的。
    pub fn add_sample(&self, dataset: i64, new: &NewSample<'_>, who: &str, now: i64) -> Result<bool> {
        let image = self.save_image(new.data)?;
        let boxes = serde_json::to_string(new.boxes)?;
        let state = if new.boxes.is_empty() { "new" } else { "labeled" };
        self.pool.write(|db| {
            let added = db.execute(
                "INSERT INTO samples(dataset, image, width, height, state, boxes, who, at, quality)
                 VALUES(?,?,?,?,?,?,?,?,?)
                 ON CONFLICT DO NOTHING",
                params![
                    dataset,
                    image,
                    new.size.0,
                    new.size.1,
                    state,
                    boxes,
                    who,
                    now,
                    new.quality
                ],
            )?;
            Ok(added == 1)
        })
    }

    /// after 是上一頁最後一筆的編號。
    pub fn samples(&self, dataset: i64, wanted: &Wanted, after: i64, limit: usize) -> Result<Vec<Sample>> {
        self.pool.read(|db| {
            let sql = format!(
                "{COLUMNS} WHERE dataset=?1 AND (?2='' OR state=?2) AND id>?3 AND (NOT ?5 OR quality<>'')
                 AND (?6='' OR EXISTS(SELECT 1 FROM json_each(boxes) WHERE value->>'class'=?6)) ORDER BY id LIMIT ?4"
            );
            let mut query = db.prepare_cached(&sql)?;
            Ok(query
                .query_map(
                    params![dataset, wanted.state, after, limit as i64, wanted.unclear, wanted.class],
                    sample,
                )?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    pub fn sample(&self, id: i64) -> Result<Sample> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached(&format!("{COLUMNS} WHERE id=?"))?;
            query.query_row([id], sample).optional()?.ok_or(Error::NoFile)
        })
    }

    pub fn sample_counts(&self, dataset: i64) -> Result<Vec<(String, i64)>> {
        self.pool.read(|db| {
            let mut query = db.prepare_cached("SELECT state, COUNT(*) FROM samples WHERE dataset=? GROUP BY state")?;
            Ok(query
                .query_map([dataset], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?)
        })
    }

    /// expected 是動手前看到的狀態；別人先改過就擋下。
    pub fn label_sample(
        &self,
        id: i64,
        expected: &str,
        state: &'static str,
        boxes: &[Label],
        who: &str,
        now: i64,
    ) -> Result<()> {
        let boxes = serde_json::to_string(boxes)?;
        self.pool.write(|db| {
            let changed = db.execute(
                "UPDATE samples SET state=?, boxes=?, who=?, at=? WHERE id=? AND state=?",
                params![state, boxes, who, now, id, expected],
            )?;
            if changed == 0 { Err(Error::Changed) } else { Ok(()) }
        })
    }

    pub fn remove_sample(&self, id: i64) -> Result<()> {
        self.pool.write(|db| {
            db.execute("DELETE FROM samples WHERE id=?", [id])?;
            Ok(())
        })
    }
}
