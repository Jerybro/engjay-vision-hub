#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use model::{Area, Check, Compare, Direction, Objects, Point, Slot};
use rules::{Found, Tracker, Watch, contains};

fn at(label: &str, x: f64, y: f64) -> Found {
    // x、y 是腳的位置
    Found {
        label: label.into(),
        score: 0.9,
        area: Area {
            x: x - 0.05,
            y: y - 0.3,
            w: 0.1,
            h: 0.3,
        },
    }
}

fn rule(check: Check) -> Objects {
    let left_half = vec![
        Point { x: 0.0, y: 0.0 },
        Point { x: 0.5, y: 0.0 },
        Point { x: 0.5, y: 1.0 },
        Point { x: 0.0, y: 1.0 },
    ];
    Objects {
        labels: vec!["person".into()],
        confidence: 0.5,
        min_height: 0.0,
        zones: vec![left_half],
        ignore: vec![],
        check,
        hold: 0,
        share: 80,
    }
}

/// 每 200 毫秒一張；回傳在哪幾張發了警報、總共走過線幾次。
fn play(rule: Objects, cooldown: u32, frames: &[Vec<Found>]) -> (Vec<usize>, u32, u32) {
    let (mut tracker, mut watch) = (Tracker::default(), Watch::new(rule, cooldown));
    let (mut fired, mut right, mut left) = (vec![], 0, 0);
    for (i, found) in frames.iter().enumerate() {
        let now = i as i64 * 200;
        let (got, crossed) = watch.update(now, &tracker.update(now, found));
        if got.is_some() {
            fired.push(i);
        }
        right += crossed.to_right;
        left += crossed.to_left;
    }
    (fired, right, left)
}

fn walk(from: f64, to: f64, steps: usize) -> Vec<Vec<Found>> {
    (0..=steps)
        .map(|i| vec![at("person", from + (to - from) * i as f64 / steps as f64, 0.6)])
        .collect()
}

const ONE: Check = Check::Count {
    compare: Compare::AtLeast,
    count: 1,
};

#[test]
fn a_point_is_inside_only_the_drawn_shape() {
    let l_shape = [(0.0, 0.0), (1.0, 0.0), (1.0, 0.4), (0.4, 0.4), (0.4, 1.0), (0.0, 1.0)].map(|(x, y)| Point { x, y });
    assert!(contains(&l_shape, Point { x: 0.2, y: 0.8 }));
    assert!(!contains(&l_shape, Point { x: 0.8, y: 0.8 }));
}

#[test]
fn entering_a_zone_fires_once_per_cooldown() {
    assert_eq!(play(rule(ONE), 3600, &walk(0.9, 0.1, 20)).0.len(), 1);
    assert_eq!(
        play(rule(ONE), 5, &vec![vec![at("person", 0.2, 0.6)]; 60]).0,
        [0, 25, 50]
    );
    assert!(
        play(rule(ONE), 5, &vec![vec![at("person", 0.8, 0.6)]; 60]).0.is_empty(),
        "在區域外"
    );
    assert!(
        play(rule(ONE), 5, &vec![vec![at("dog", 0.2, 0.6)]; 60]).0.is_empty(),
        "不是要找的"
    );
}

#[test]
fn ignored_places_weak_and_tiny_hits_do_not_count() {
    let frames = vec![vec![at("person", 0.2, 0.6)]; 5];
    let mut r = rule(ONE);
    r.confidence = 0.95;
    assert!(play(r, 5, &frames).0.is_empty());
    let mut r = rule(ONE);
    r.min_height = 0.5;
    assert!(play(r, 5, &frames).0.is_empty());
    let mut r = rule(ONE);
    r.ignore = r.zones.clone();
    assert!(play(r, 5, &frames).0.is_empty());
}

#[test]
fn a_condition_must_hold_long_enough() {
    let mut r = rule(ONE);
    (r.hold, r.share) = (2, 80);
    let on = vec![at("person", 0.2, 0.6)];
    assert_eq!(play(r.clone(), 3600, &vec![on.clone(); 30]).0, [10]);
    assert!(play(r.clone(), 3600, &vec![on.clone(); 9]).0.is_empty(), "不到兩秒");
    let flicker: Vec<_> = (0..40).map(|i| if i % 2 == 0 { on.clone() } else { vec![] }).collect();
    assert!(play(r, 3600, &flicker).0.is_empty(), "只有一半的畫面成立");
}

#[test]
fn an_outage_is_not_an_empty_post() {
    let mut r = rule(Check::Absent);
    r.hold = 10;
    let mut watch = Watch::new(r, 5);
    assert!(watch.update(0, &[]).0.is_none());
    assert!(watch.update(60_000, &[]).0.is_none(), "中間沒有畫面，不能說沒人");
    assert!((0..60).any(|i| watch.update(60_200 + i * 200, &[]).0.is_some()));
}

#[test]
fn staying_counts_the_same_person_only() {
    let stay = rule(Check::Stay { seconds: 4 });
    assert_eq!(
        play(stay.clone(), 3600, &vec![vec![at("person", 0.2, 0.6)]; 40]).0,
        [20]
    );
    // 一直有人，但每兩秒換一個、站在不同地方；六秒後才有人再站到同一處
    let spots = [(0.08, 0.4), (0.42, 0.95), (0.08, 0.95), (0.42, 0.4)];
    let changing: Vec<_> = (0..80)
        .map(|i| vec![at("person", spots[i / 10 % 4].0, spots[i / 10 % 4].1)])
        .collect();
    assert!(play(stay.clone(), 3600, &changing).0.is_empty());
    // 被擋住一秒還算同一個
    let blocked: Vec<_> = (0..40)
        .map(|i| {
            if (8..13).contains(&i) {
                vec![]
            } else {
                vec![at("person", 0.2, 0.6)]
            }
        })
        .collect();
    assert_eq!(play(stay, 3600, &blocked).0, [20]);
}

#[test]
fn crossing_a_line_counts_each_direction_once() {
    let line = |direction, every| {
        rule(Check::Cross {
            from: Point { x: 0.5, y: 1.0 },
            to: Point { x: 0.5, y: 0.0 },
            direction,
            every,
        })
    };
    let round_trip = [walk(0.2, 0.8, 15), walk(0.8, 0.2, 15)].concat();
    let (fired, right, left) = play(line(Direction::Any, 0), 5, &round_trip);
    assert_eq!((fired.len(), right, left), (0, 1, 1), "0 只計數");
    assert_eq!(play(line(Direction::ToRight, 1), 5, &round_trip).0.len(), 1);
    let wrong_way = play(line(Direction::ToLeft, 1), 5, &round_trip).0;
    assert!(wrong_way.len() == 1 && wrong_way[0] > 15);
    // 停在線上來回晃的範圍很小，沒有走過去
    let beside: Vec<_> = (0..30)
        .map(|i| vec![at("person", 0.45 + 0.02 * f64::from(i % 2), 0.6)])
        .collect();
    assert_eq!(play(line(Direction::Any, 1), 5, &beside), (vec![], 0, 0));
    // 線只到畫面一半，從線的下面繞過去不算
    let short = rule(Check::Cross {
        from: Point { x: 0.5, y: 0.3 },
        to: Point { x: 0.5, y: 0.0 },
        direction: Direction::Any,
        every: 1,
    });
    assert_eq!(play(short, 5, &round_trip), (vec![], 0, 0));
}

#[test]
fn missing_helmet_is_judged_per_person() {
    let person = at("person", 0.2, 0.6);
    let helmet = Found {
        label: "helmet".into(),
        score: 0.9,
        area: Area {
            x: 0.17,
            y: 0.3,
            w: 0.06,
            h: 0.06,
        },
    };
    let r = rule(Check::Pair {
        other: vec!["helmet".into()],
        present: false,
    });
    assert!(
        play(r.clone(), 5, &vec![vec![person.clone(), helmet.clone()]; 3])
            .0
            .is_empty()
    );
    assert_eq!(
        play(r, 5, &vec![vec![person, at("person", 0.4, 0.9), helmet]; 3]).0,
        [0],
        "第二個人沒戴"
    );
}

#[test]
fn night_shift_belongs_to_the_day_it_starts() {
    let monday_night = [Slot {
        days: vec![1],
        from: 22 * 60,
        to: 6 * 60,
    }];
    let on = |day, hour: u32| model::task::in_schedule(&monday_night, day, hour * 60);
    assert!(on(1, 23) && on(2, 5));
    assert!(!on(1, 5) && !on(2, 23) && !on(2, 6));
    assert!(model::task::in_schedule(&[], 3, 0));
    let sunday = [Slot {
        days: vec![7],
        from: 1200,
        to: 60,
    }];
    assert!(model::task::in_schedule(&sunday, 1, 30));
}
