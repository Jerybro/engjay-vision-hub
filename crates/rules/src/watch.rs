//! 一條物件規則的狀態。

use std::collections::{HashMap, VecDeque};

use model::{Area, Check, Compare, Direction, Objects, Point};

use crate::{Track, center, contains, side, track::LOST};

/// 畫面中斷超過這麼久，前後就不能連起來算
const GAP: i64 = LOST;
/// 離線不到畫面的 1% 還看不出在哪一邊；框本來就會抖
const NEAR: f64 = 0.01;

#[derive(Clone, Debug, PartialEq)]
pub struct Fired {
    pub areas: Vec<Area>,
    pub note: String,
}

/// 這張畫面有幾個走過線：（由左往右, 由右往左）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Crossings {
    pub to_right: u32,
    pub to_left: u32,
}

pub struct Watch {
    rule: Objects,
    cooldown: i64,
    window: VecDeque<(i64, bool)>,
    /// 每個目標從什麼時候待在區域裡、最後一次在是什麼時候
    inside: HashMap<u64, (i64, i64)>,
    /// 每個目標上一次確定在線的哪一邊時，腳的位置和時間
    sides: HashMap<u64, (Point, i64)>,
    crossed: u32,
    last_frame: Option<i64>,
    last_fired: Option<i64>,
}

impl Watch {
    pub fn new(rule: Objects, cooldown_seconds: u32) -> Self {
        Self {
            rule,
            cooldown: i64::from(cooldown_seconds) * 1000,
            window: VecDeque::new(),
            inside: HashMap::new(),
            sides: HashMap::new(),
            crossed: 0,
            last_frame: None,
            last_fired: None,
        }
    }

    fn wanted(&self, track: &Track) -> bool {
        let rule = &self.rule;
        rule.labels.contains(&track.label)
            && track.score >= rule.confidence
            && track.area.h >= rule.min_height
            && !rule.ignore.iter().any(|z| contains(z, center(&track.area)))
    }

    fn in_zone(&self, track: &Track) -> bool {
        self.rule.zones.is_empty() || self.rule.zones.iter().any(|z| contains(z, track.foot()))
    }

    /// 餵一張畫面，at 是毫秒。回傳該不該發警報，以及走過線的數量。
    pub fn update(&mut self, at: i64, tracks: &[Track]) -> (Option<Fired>, Crossings) {
        if self.last_frame.is_some_and(|last| at - last > GAP) {
            self.window.clear();
            self.inside.clear();
            self.sides.clear();
        }
        self.last_frame = Some(at);
        let wanted: Vec<&Track> = tracks.iter().filter(|t| self.wanted(t)).collect();
        let here: Vec<&Track> = wanted.iter().copied().filter(|t| self.in_zone(t)).collect();
        let mut crossings = Crossings::default();
        let (holds, hits, note) = match &self.rule.check {
            Check::Count { compare, count } => {
                let now = here.len() as u32;
                let holds = match compare {
                    Compare::AtLeast => now >= *count,
                    Compare::AtMost => now <= *count,
                };
                (holds, here, format!("區域內有 {now} 個"))
            }
            Check::Absent => (here.is_empty(), Vec::new(), "區域內沒有目標".to_owned()),
            Check::Stay { seconds } => {
                let limit = i64::from(*seconds) * 1000;
                for t in &here {
                    self.inside.entry(t.id).or_insert((at, at)).1 = at;
                }
                self.inside.retain(|_, (_, last)| at - *last <= GAP);
                let since = |t: &Track| self.inside.get(&t.id).map_or(0, |(first, _)| at - first);
                let long: Vec<&Track> = here.into_iter().filter(|t| since(t) >= limit).collect();
                let longest = long.iter().map(|t| since(t)).max().unwrap_or_default() / 1000;
                (!long.is_empty(), long, format!("已停留 {longest} 秒"))
            }
            Check::Pair { other, present } => {
                let things: Vec<&Track> = tracks
                    .iter()
                    .filter(|t| other.contains(&t.label) && t.score >= self.rule.confidence)
                    .collect();
                let has = |t: &Track| things.iter().any(|o| together(&t.area, &o.area));
                let hits: Vec<&Track> = here.into_iter().filter(|t| has(t) == *present).collect();
                let note = format!(
                    "{} 個目標{}{}",
                    hits.len(),
                    if *present { "有" } else { "沒有" },
                    other.join("、")
                );
                (!hits.is_empty(), hits, note)
            }
            Check::Cross {
                from,
                to,
                direction,
                every,
            } => {
                let mut hits = Vec::new();
                for t in &wanted {
                    let now = t.foot();
                    let new = side(*from, *to, now);
                    // 踩在線上算還沒過，走開了才算；只跟自己上次確定的位置比，中間漏看幾張也不會少算
                    if new.abs() < NEAR {
                        self.sides.entry(t.id).and_modify(|(_, seen)| *seen = at);
                        continue;
                    }
                    let Some((before, _)) = self.sides.insert(t.id, (now, at)) else {
                        continue;
                    };
                    let old = side(*from, *to, before);
                    let straddles = side(before, now, *from) * side(before, now, *to) < 0.0;
                    let rightward = new > 0.0;
                    if !straddles || (old > 0.0) == rightward {
                        continue;
                    }
                    if rightward {
                        crossings.to_right += 1;
                    } else {
                        crossings.to_left += 1;
                    }
                    if matches!(
                        (direction, rightward),
                        (Direction::Any, _) | (Direction::ToRight, true) | (Direction::ToLeft, false)
                    ) {
                        hits.push(*t);
                    }
                }
                self.sides.retain(|_, (_, seen)| at - *seen <= GAP);
                self.crossed += hits.len() as u32;
                let reached = *every > 0 && self.crossed >= *every;
                let note = format!("累積 {} 個走過線", self.crossed);
                if reached {
                    self.crossed = 0;
                }
                // 走過線是一瞬間的事，不看持續多久，也不受間隔影響累積
                let fired = (reached && self.rested(at)).then(|| Fired {
                    areas: hits.iter().map(|t| t.area).collect(),
                    note,
                });
                if fired.is_some() {
                    self.last_fired = Some(at);
                }
                return (fired, crossings);
            }
        };
        let fired = Fired {
            areas: hits.iter().map(|t| t.area).collect(),
            note,
        };
        if self.held(at, holds) && self.rested(at) {
            self.last_fired = Some(at);
            return (Some(fired), crossings);
        }
        (None, crossings)
    }

    fn rested(&self, at: i64) -> bool {
        self.last_fired.is_none_or(|last| at - last >= self.cooldown)
    }

    /// 這張成立，而且過去 hold 秒裡夠多張成立。
    fn held(&mut self, at: i64, holds: bool) -> bool {
        let hold = i64::from(self.rule.hold) * 1000;
        if hold == 0 {
            return holds;
        }
        self.window.push_back((at, holds));
        // 多留一張比視窗更早的，才知道已經看滿了
        while self.window.get(1).is_some_and(|(t, _)| at - t >= hold) {
            self.window.pop_front();
        }
        let full = self.window.front().is_some_and(|(t, _)| at - t >= hold);
        let good = self.window.iter().filter(|(_, ok)| *ok).count();
        holds && full && good * 100 >= self.window.len() * self.rule.share as usize
    }
}

/// 比較小的那個有一半以上在另一個裡面：人戴著安全帽，或人在貨車旁邊。
fn together(a: &Area, b: &Area) -> bool {
    let small = (a.w * a.h).min(b.w * b.h);
    small > 0.0 && crate::shared(a, b) / small >= 0.5
}
