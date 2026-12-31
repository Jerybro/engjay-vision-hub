#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use chrono::NaiveDate;
use chrono_tz::Asia::Taipei;
use model::{Draft, Status, Verdict};
use store::{Filter, Store};

const MIDNIGHT: i64 = 1_798_128_000; // 2026-12-25 00:00 台北

fn add(store: &Store, id: &str, at: i64, channel: &str) -> i64 {
    let draft = Draft {
        source_id: id.into(),
        kind: "FireDetection".into(),
        channel_id: "1".into(),
        channel_name: channel.into(),
        happened_at: at,
        severity: model::Severity::Medium,
        task: None,
        detail: String::new(),
        image: Err("無".into()),
        areas: vec![],
    };
    store.save_event(1, &draft, at).unwrap().0
}

fn open() -> (tempfile::TempDir, Store) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), Taipei).unwrap();
    store.add_device("d", 0).unwrap();
    (folder, store)
}

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
}

#[test]
fn numbers_are_counted_by_hand() {
    let (_f, store) = open();
    let a = add(&store, "a", MIDNIGHT, "門");
    let b = add(&store, "b", MIDNIGHT + 3600, "門");
    let c = add(&store, "c", MIDNIGHT + 86_399, "=倉");
    add(&store, "d", MIDNIGHT + 7200, "門");
    add(&store, "昨天", MIDNIGHT - 1, "門");
    add(&store, "明天", MIDNIGHT + 86_400, "門");
    store
        .handle(a, Status::Open, Status::Confirmed, "甲", "", MIDNIGHT + 600)
        .unwrap();
    store
        .handle(b, Status::Open, Status::FalseAlarm, "甲", "", MIDNIGHT + 3600 + 1200)
        .unwrap();
    store
        .handle(c, Status::Open, Status::Ignored, "甲", "", MIDNIGHT + 86_399 + 60)
        .unwrap();
    store.set_verdict(a, Verdict::Supported, "", "", "m").unwrap();
    store.set_verdict(b, Verdict::Supported, "", "", "m").unwrap();
    store.set_verdict(c, Verdict::Rejected, "", "", "m").unwrap();

    let s = report::summary(&store, day(25), day(25), &Filter::default()).unwrap();
    assert_eq!(s.total, 4);
    assert_eq!((s.handled.part, s.handled.whole, s.handled.percent), (3, 4, Some(75.0)));
    assert_eq!((s.false_rate.part, s.false_rate.whole), (1, 2));
    assert_eq!((s.ai_agree.part, s.ai_agree.whole), (1, 2));
    assert_eq!(s.median_minutes, Some(10.0));
    assert_eq!(
        (s.channels[0].hours[0], s.channels[0].hours[1], s.channels[1].hours[23]),
        (1, 1, 1)
    );
    let two = report::summary(&store, day(24), day(26), &Filter::default()).unwrap();
    assert_eq!(two.days.iter().map(|d| d.count).collect::<Vec<_>>(), [1, 4, 1]);
}

#[test]
fn empty_period_has_no_percent() {
    let (_f, store) = open();
    let s = report::summary(&store, day(1), day(2), &Filter::default()).unwrap();
    assert_eq!(
        (
            s.total,
            s.handled.percent,
            s.false_rate.percent,
            s.median_minutes,
            s.days.len()
        ),
        (0, None, None, None, 2)
    );
}

#[test]
fn csv_cannot_run_formulas() {
    let (_f, store) = open();
    add(&store, "a", MIDNIGHT, "=cmd|' /C calc'!A0");
    let text = String::from_utf8(report::csv(&store, day(25), day(25), &Filter::default()).unwrap()).unwrap();
    assert!(text.starts_with('\u{feff}') && text.contains(",'=cmd|"), "{text}");
    assert_eq!(text.lines().count(), 2);
}
