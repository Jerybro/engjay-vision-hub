//! 規則判斷：把一張張畫面的偵測結果變成「這時候該發警報」。純計算，時間由外面給，所以同樣的輸入一定同樣的結果。

mod track;
mod watch;

use model::{Area, Point};

pub use track::{Track, Tracker};
pub use watch::{Crossings, Fired, Watch};

/// 模型在一張畫面上找到的一個東西。
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub label: String,
    pub score: f32,
    pub area: Area,
}

/// 腳底的位置：框的下緣中間。人站在哪裡看腳，不看頭。
pub fn foot(area: &Area) -> Point {
    Point {
        x: area.x + area.w / 2.0,
        y: area.y + area.h,
    }
}

pub fn center(area: &Area) -> Point {
    Point {
        x: area.x + area.w / 2.0,
        y: area.y + area.h / 2.0,
    }
}

/// 兩個框重疊的面積 ÷ 合起來的面積。
pub fn overlap(a: &Area, b: &Area) -> f64 {
    let shared = shared(a, b);
    let whole = a.w * a.h + b.w * b.h - shared;
    if whole > 0.0 { shared / whole } else { 0.0 }
}

fn shared(a: &Area, b: &Area) -> f64 {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    w.max(0.0) * h.max(0.0)
}

/// 貼在畫面邊上的點往內挪這麼多，區域畫到邊就算在裡面
const EDGE: f64 = 0.0005;

/// 點在不在多邊形裡：往右畫一條線，穿過奇數個邊就是在裡面。
pub fn contains(zone: &[Point], p: Point) -> bool {
    let p = Point {
        x: p.x.clamp(EDGE, 1.0 - EDGE),
        y: p.y.clamp(EDGE, 1.0 - EDGE),
    };
    let next = zone.iter().cycle().skip(1);
    zone.iter()
        .zip(next)
        .filter(|(a, b)| (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x)
        .count()
        % 2
        == 1
}

/// p 離 a→b 這條線多遠；大於 0 是在右手邊（畫面座標 y 往下）。
fn side(a: Point, b: Point, p: Point) -> f64 {
    let long = (b.x - a.x).hypot(b.y - a.y);
    if long > 0.0 {
        ((b.x - a.x) * (p.y - a.y) - (b.y - a.y) * (p.x - a.x)) / long
    } else {
        0.0
    }
}
