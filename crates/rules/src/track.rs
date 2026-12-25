//! 把前後畫面裡的同一個東西認成同一個。

use model::{Area, Point};

use crate::{Found, center, foot, overlap};

/// 多久沒看到就當作離開
const LOST: i64 = 2000;

#[derive(Clone, Debug)]
pub struct Track {
    pub id: u64,
    pub label: String,
    pub area: Area,
    pub score: f32,
    /// 上一次看到時腳的位置
    pub before: Option<Point>,
    seen: i64,
}

impl Track {
    pub fn foot(&self) -> Point {
        foot(&self.area)
    }
}

#[derive(Default)]
pub struct Tracker {
    tracks: Vec<Track>,
    next: u64,
}

/// 越大越像同一個；0 代表不可能。重疊就看重疊，沒重疊但很近（動得快）也算。
fn likeness(track: &Track, found: &Found) -> f64 {
    if track.label != found.label {
        return 0.0;
    }
    let (a, b) = (center(&track.area), center(&found.area));
    let distance = (a.x - b.x).hypot(a.y - b.y);
    let reach = track.area.w.max(track.area.h).max(0.03);
    let near = (1.0 - distance / reach).max(0.0);
    let overlap = overlap(&track.area, &found.area);
    if overlap > 0.1 { 1.0 + overlap } else { near * 0.5 }
}

impl Tracker {
    /// 餵一張畫面，回傳這張畫面上看得到的東西。
    pub fn update(&mut self, at: i64, found: &[Found]) -> Vec<Track> {
        self.tracks.retain(|t| at - t.seen <= LOST);
        let mut pairs: Vec<(f64, usize, usize)> = Vec::new();
        for (i, track) in self.tracks.iter().enumerate() {
            for (j, one) in found.iter().enumerate() {
                let like = likeness(track, one);
                if like > 0.0 {
                    pairs.push((like, i, j));
                }
            }
        }
        pairs.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (mut taken, mut matched) = (vec![false; self.tracks.len()], vec![false; found.len()]);
        for (_, i, j) in pairs {
            let (Some(used), Some(done), Some(track), Some(one)) = (
                taken.get_mut(i),
                matched.get_mut(j),
                self.tracks.get_mut(i),
                found.get(j),
            ) else {
                continue;
            };
            if !*used && !*done {
                (*used, *done) = (true, true);
                track.before = Some(track.foot());
                (track.area, track.score, track.seen) = (one.area, one.score, at);
            }
        }
        for (one, _) in found.iter().zip(matched).filter(|(_, done)| !done) {
            self.next += 1;
            self.tracks.push(Track {
                id: self.next,
                label: one.label.clone(),
                area: one.area,
                score: one.score,
                before: None,
                seen: at,
            });
        }
        self.tracks.iter().filter(|t| t.seen == at).cloned().collect()
    }
}
