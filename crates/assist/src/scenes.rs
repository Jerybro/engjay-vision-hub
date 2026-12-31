use std::collections::HashSet;

use brain::Brain;
use model::kinds;
use serde::Serialize;
use store::{Scene, SceneFilter, Store};

use crate::{Error, Visible};

/// 沒有向量模型時，最多拿最近這麼多筆來比字面
const LITERAL: usize = 5000;

#[derive(Clone, Debug, Serialize)]
pub struct Hit {
    #[serde(flatten)]
    pub scene: Scene,
    pub camera_name: String,
    /// 0–100；沒有給要找的內容就沒有
    pub match_percent: Option<u8>,
}

/// 相鄰兩個字一組；中文不用斷詞就能比像不像。
fn pairs(text: &str) -> HashSet<(char, char)> {
    let clean: Vec<char> = text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
    clean.iter().copied().zip(clean.iter().copied().skip(1)).collect()
}

/// 回傳（怎麼理解這句話, 找到的畫面）。
pub fn find(
    store: &Store,
    brain: Option<&Brain>,
    text: &str,
    visible: &Visible,
    now: i64,
    limit: usize,
) -> Result<(Vec<String>, Vec<Hit>), Error> {
    let names: Vec<String> = visible.values().cloned().collect();
    let query = search::parse(text, now, store.zone(), &names);
    let asked = &query.filter;
    let cameras = visible
        .iter()
        .filter(|(_, name)| asked.channels.is_empty() || asked.channels.contains(name));
    let filter = SceneFilter {
        cameras: cameras.map(|(id, _)| *id).collect(),
        start: asked.start,
        end: asked.end,
        words: Vec::new(),
    };
    let mut wanted: Vec<String> = asked.words.clone();
    for kind in &asked.kinds {
        let name = kinds::name(kind).to_owned();
        if !wanted.contains(&name) {
            wanted.push(name);
        }
    }
    let wanted = wanted.join(" ");
    let meaning = match brain {
        Some(b) if !wanted.is_empty() => b.embed(&wanted)?,
        _ => None,
    };
    let ranked: Vec<(Scene, Option<f32>)> = if wanted.is_empty() {
        store.scenes(&filter, LITERAL)?.into_iter().map(|s| (s, None)).collect()
    } else if let Some(meaning) = meaning {
        store
            .scenes_like(&filter, &meaning, limit * 4)?
            .into_iter()
            .map(|(s, like)| (s, Some(like)))
            .collect()
    } else {
        let want = pairs(&wanted);
        let mut all: Vec<(Scene, Option<f32>)> = store
            .scenes(&filter, LITERAL)?
            .into_iter()
            .map(|s| {
                let same = pairs(&s.caption).intersection(&want).count();
                let like = same as f32 / want.len().max(1) as f32;
                (s, Some(like))
            })
            .filter(|(_, like)| like.is_some_and(|v| v > 0.0))
            .collect();
        all.sort_by(|a, b| b.1.unwrap_or_default().total_cmp(&a.1.unwrap_or_default()));
        all
    };
    let in_hours = |s: &Scene| {
        let hour = store.day_hour(s.at).1 as u32;
        asked.hours.is_none_or(|(a, b)| {
            if a < b {
                (a..b).contains(&hour)
            } else {
                hour >= a || hour < b
            }
        })
    };
    let hits = ranked
        .into_iter()
        .filter(|(s, _)| in_hours(s))
        .take(limit)
        .map(|(scene, like)| Hit {
            camera_name: visible.get(&scene.camera).cloned().unwrap_or_default(),
            match_percent: like.map(|v| (v.clamp(0.0, 1.0) * 100.0).round() as u8),
            scene,
        })
        .collect();
    Ok((query.understood, hits))
}
