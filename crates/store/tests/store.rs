#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use chrono_tz::Asia::Taipei;
use model::{Draft, Status, Verdict};
use store::{Error, Filter, Store};

const NOON: i64 = 1_798_171_200; // 2026-12-25 12:00 台北

fn open() -> (tempfile::TempDir, Store, i64) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), Taipei).unwrap();
    let token = store.add_device("一號機", NOON).unwrap();
    let device = store.device_by_token(&token).unwrap().unwrap();
    (folder, store, device)
}

fn draft(id: &str, at: i64) -> Draft {
    Draft {
        source_id: id.into(),
        kind: "EnterArea".into(),
        channel_id: "1".into(),
        channel_name: "倉庫_A".into(),
        happened_at: at,
        severity: model::Severity::Medium,
        task: None,
        detail: String::new(),
        image: Ok(b"\xff\xd8\xff picture".to_vec()),
        areas: vec![],
    }
}

#[test]
fn same_alarm_is_saved_once_per_device() {
    let (_f, store, device) = open();
    let (first, new) = store.save_event(device, &draft("a", NOON), NOON).unwrap();
    assert!(new);
    assert_eq!(
        store.save_event(device, &draft("a", NOON), NOON).unwrap(),
        (first, false)
    );
    store.add_device("二號機", NOON).unwrap();
    assert!(store.save_event(device + 1, &draft("a", NOON), NOON).unwrap().1);
}

#[test]
fn second_person_cannot_overwrite_the_first() {
    let (_f, store, device) = open();
    let (id, _) = store.save_event(device, &draft("a", NOON), NOON).unwrap();
    store
        .handle(id, Status::Open, Status::Confirmed, "甲", "", NOON)
        .unwrap();
    let late = store.handle(id, Status::Open, Status::FalseAlarm, "乙", "", NOON);
    assert!(matches!(late, Err(Error::Changed)));
    assert_eq!(store.event(id).unwrap().status, Status::Confirmed);
    assert_eq!(store.actions(id).unwrap().len(), 1);
    assert!(matches!(
        store.handle(99, Status::Open, Status::Ignored, "甲", "", NOON),
        Err(Error::NoEvent)
    ));
}

#[test]
fn reopening_clears_the_handled_time() {
    let (_f, store, device) = open();
    let (id, _) = store.save_event(device, &draft("a", NOON), NOON).unwrap();
    store
        .handle(id, Status::Open, Status::Ignored, "甲", "", NOON + 60)
        .unwrap();
    assert_eq!(store.event(id).unwrap().handled_at, Some(NOON + 60));
    store
        .handle(id, Status::Ignored, Status::Open, "甲", "按錯", NOON + 90)
        .unwrap();
    assert_eq!(store.event(id).unwrap().handled_at, None);
}

#[test]
fn pages_neither_skip_nor_repeat_when_times_are_equal() {
    let (_f, store, device) = open();
    for i in 0..7 {
        store.save_event(device, &draft(&i.to_string(), NOON), NOON).unwrap();
    }
    let (mut seen, mut before) = (Vec::new(), None);
    loop {
        let page = store.events(&Filter::default(), 3, before).unwrap();
        let Some(last) = page.last() else { break };
        before = Some((last.happened_at, last.id));
        seen.extend(page.iter().map(|e| e.id));
    }
    assert_eq!(seen, [7, 6, 5, 4, 3, 2, 1]);
}

#[test]
fn hours_use_local_time_and_can_cross_midnight() {
    let (_f, store, device) = open();
    for (id, hours) in [("noon", 0), ("11pm", 11), ("2am", 14), ("6am", 18)] {
        store.save_event(device, &draft(id, NOON + hours * 3600), NOON).unwrap();
    }
    let night = Filter {
        hours: Some((22, 6)),
        ..Filter::default()
    };
    assert_eq!(store.count(&night).unwrap(), 2);
    let day = Filter {
        hours: Some((6, 13)),
        ..Filter::default()
    };
    assert_eq!(store.count(&day).unwrap(), 2);
}

#[test]
fn special_characters_in_words_are_plain_text() {
    let (_f, store, device) = open();
    store.save_event(device, &draft("a", NOON), NOON).unwrap();
    let hits = |word: &str| {
        store
            .count(&Filter {
                words: vec![word.into()],
                ..Filter::default()
            })
            .unwrap()
    };
    assert_eq!(
        (hits("庫_A"), hits("庫%A"), hits("%"), hits("' OR 1=1 --")),
        (1, 0, 0, 0)
    );
}

#[test]
fn newer_database_is_refused_and_untouched() {
    let folder = tempfile::tempdir().unwrap();
    drop(Store::open(folder.path(), Taipei).unwrap());
    let db = rusqlite::Connection::open(folder.path().join("hub.db")).unwrap();
    db.pragma_update(None, "user_version", 9).unwrap();
    assert!(matches!(
        Store::open(folder.path(), Taipei),
        Err(Error::Version { found: 9, .. })
    ));
}

#[test]
fn token_and_device_names() {
    let (_f, store, _) = open();
    assert!(store.device_by_token("wrong").unwrap().is_none());
    assert!(matches!(store.add_device("一號機", NOON), Err(Error::NameTaken(_, _))));
}

#[test]
fn missing_image_file_is_reported() {
    let (folder, store, device) = open();
    let (id, _) = store.save_event(device, &draft("a", NOON), NOON).unwrap();
    assert!(store.image_path(id).unwrap().is_file());
    std::fs::remove_dir_all(folder.path().join("images")).unwrap();
    assert!(matches!(store.image_path(id), Err(Error::NoImage)));
}

#[test]
fn failed_checks_can_be_retried() {
    let (_f, store, device) = open();
    let (id, _) = store.save_event(device, &draft("a", NOON), NOON).unwrap();
    store.set_verdict(id, Verdict::Failed, "斷線", "", "m").unwrap();
    assert_eq!(store.verify_counts().unwrap(), (0, 1));
    assert!(store.next_unverified(&[]).unwrap().is_none());
    assert_eq!(store.retry_failed().unwrap(), 1);
    assert_eq!(store.next_unverified(&[]).unwrap().unwrap().id, id);
}
