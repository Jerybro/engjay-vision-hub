//! 獨立查證抓到的誤判，每個測試描述應有的行為。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use model::{Area, Check, Compare, Direction, Objects, Point};
use rules::{Found, Tracker, Watch};

fn thing(label: &str, score: f32, x: f64, y: f64, w: f64, h: f64) -> Found {
    Found {
        label: label.into(),
        score,
        area: Area { x, y, w, h },
    }
}

fn rule(check: Check) -> Objects {
    Objects {
        labels: vec!["person".into()],
        confidence: 0.4,
        min_height: 0.0,
        zones: vec![],
        ignore: vec![],
        check,
        hold: 0,
        share: 80,
    }
}

/// 每 200 毫秒一張。回傳（發了幾次, 往右, 往左）。
fn play(rule: Objects, frames: &[Vec<Found>]) -> (usize, u32, u32) {
    let (mut tracker, mut watch) = (Tracker::default(), Watch::new(rule, 5));
    let (mut fired, mut right, mut left) = (0, 0, 0);
    for (i, found) in frames.iter().enumerate() {
        let at = i as i64 * 200;
        let (got, crossed) = watch.update(at, &tracker.update(at, found));
        fired += usize::from(got.is_some());
        right += crossed.to_right;
        left += crossed.to_left;
    }
    (fired, right, left)
}

fn whole_picture() -> Vec<Point> {
    [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]
        .map(|(x, y)| Point { x, y })
        .to_vec()
}

/// 坐在鏡頭前、下半身被畫面下緣切掉的人；區域畫到畫面最下面。
#[test]
fn a_person_cut_by_the_bottom_edge_is_still_at_the_post() {
    let sitting = vec![vec![thing("person", 0.9, 0.4, 0.5, 0.2, 0.5)]; 60];
    let mut absent = rule(Check::Absent);
    absent.zones = vec![whole_picture()];
    absent.hold = 3;
    assert_eq!(play(absent, &sitting).0, 0, "人一直在，卻發了離崗");
}

#[test]
fn an_intruder_cut_by_the_bottom_edge_is_seen() {
    let near = vec![vec![thing("person", 0.9, 0.4, 0.5, 0.2, 0.5)]; 60];
    let mut enter = rule(Check::Count {
        compare: Compare::AtLeast,
        count: 1,
    });
    enter.zones = vec![whole_picture()];
    assert!(play(enter, &near).0 > 0, "整個畫面都是禁區，人站在鏡頭前卻沒發");
}

/// 內建情境「人車太近」：人和車的框重疊就發。
#[test]
fn a_person_in_front_of_a_truck_is_too_close() {
    let both = vec![
        vec![
            thing("person", 0.9, 0.45, 0.4, 0.1, 0.4),
            thing("truck", 0.9, 0.2, 0.1, 0.6, 0.7)
        ];
        30
    ];
    let mut near = rule(Check::Pair {
        other: vec!["truck".into(), "forklift".into()],
        present: true,
    });
    near.hold = 1;
    assert!(play(near, &both).0 > 0, "人整個在貨車的框裡，卻沒發");
}

fn line() -> Check {
    Check::Cross {
        from: Point { x: 0.5, y: 1.0 },
        to: Point { x: 0.5, y: 0.0 },
        direction: Direction::Any,
        every: 1,
    }
}

/// 同一台攝影機另一個任務門檻較低時，追蹤也會收到低分的框（watcher 用所有任務的最低門檻去偵測）。
/// 過線那一張剛好低於這個任務的門檻，就永遠不會算到。
#[test]
fn a_weak_frame_on_the_line_does_not_lose_the_crossing() {
    let walk = |least: f32| -> Vec<Vec<Found>> {
        (0..=10)
            .map(|i| {
                let x = 0.21 + 0.06 * f64::from(i);
                let score = if x > 0.48 && x < 0.54 { 0.38 } else { 0.9 };
                Some(thing("person", score, x - 0.05, 0.3, 0.1, 0.3))
                    .into_iter()
                    .filter(|f| f.score >= least)
                    .collect()
            })
            .collect()
    };
    let alone = play(rule(line()), &walk(0.4));
    let with_other_task = play(rule(line()), &walk(0.25));
    assert_eq!(
        alone, with_other_task,
        "多開一個不相干的任務，過線就少算（左：只有這個任務；右：另一個任務門檻 0.25）"
    );
}

/// 人站在線上，框每張抖動 0.4% 畫面寬。
#[test]
fn standing_on_the_line_is_not_a_stream_of_people() {
    let still: Vec<_> = (0..300)
        .map(|i| vec![thing("person", 0.9, 0.448 + 0.004 * f64::from(i % 2), 0.3, 0.1, 0.3)])
        .collect();
    let (_, right, left) = play(rule(line()), &still);
    assert!(right + left <= 2, "一個人站著一分鐘，算成過線 {} 次", right + left);
}

/// 停好的車被經過的東西擋住 2.4 秒，回來後位置完全一樣。
#[test]
fn a_short_block_does_not_restart_the_parking_clock() {
    let parked = vec![thing("person", 0.9, 0.4, 0.4, 0.2, 0.2)];
    let frames: Vec<_> = (0..600)
        .map(|i| if i % 100 < 12 { vec![] } else { parked.clone() })
        .collect(); // 每 20 秒被擋 2.4 秒，共 2 分鐘
    assert!(
        play(rule(Check::Stay { seconds: 30 }), &frames).0 > 0,
        "停了兩分鐘，30 秒的停留一次都沒發"
    );
}
