#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use chrono_tz::Asia::Taipei;
use model::{Camera, Draft, Role, Severity, Site};
use store::{Error, Filter, SceneFilter, Store};

fn open() -> (tempfile::TempDir, Store) {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(folder.path(), Taipei).unwrap();
    (folder, store)
}

fn site(name: &str) -> Site {
    Site {
        name: name.into(),
        note: String::new(),
        plan: None,
    }
}

fn camera(name: &str, device: Option<i64>) -> Camera {
    Camera {
        name: name.into(),
        site: 1,
        url: String::new(),
        active: true,
        fps: 5,
        record: false,
        keep_days: 7,
        describe: 0,
        clear: false,
        device,
        channel: "3".into(),
        spot: None,
    }
}

fn draft(id: &str, channel: &str, task: Option<i64>) -> Draft {
    Draft {
        source_id: id.into(),
        kind: "EnterArea".into(),
        channel_id: channel.into(),
        channel_name: "門口".into(),
        happened_at: 1000,
        severity: Severity::Medium,
        task,
        detail: String::new(),
        image: Err("沒有".into()),
        areas: vec![],
    }
}

#[test]
fn two_people_editing_cannot_overwrite_each_other() {
    let (_f, store) = open();
    let id = store.add_doc(&site("一廠"), 0).unwrap();
    let seen = store.doc::<Site>(id).unwrap();
    store.save_doc(id, seen.version, &site("一廠東區"), 1).unwrap();
    assert!(matches!(
        store.save_doc(id, seen.version, &site("一廠西區"), 2),
        Err(Error::Changed)
    ));
    assert_eq!(store.doc::<Site>(id).unwrap().body.name, "一廠東區");
    assert!(matches!(store.add_doc(&site("一廠東區"), 3), Err(Error::NameTaken(..))));
    assert!(matches!(store.add_doc(&site(" "), 3), Err(Error::Unfit(_))));
    assert!(
        matches!(store.doc::<Camera>(id), Err(Error::NoDoc(_))),
        "編號對但種類不對"
    );
    store.remove_doc::<Site>(id).unwrap();
    assert!(store.docs::<Site>().unwrap().is_empty());
}

#[test]
fn the_last_admin_stays_and_changes_log_people_out() {
    let (_f, store) = open();
    let boss = store.add_user("主管", "x", Role::Admin, &[]).unwrap();
    let guard = store.add_user("警衛", "x", Role::Viewer, &[1]).unwrap();
    let token = store.open_session(guard, 100, 0).unwrap();
    assert_eq!(store.session_user(&token, 50).unwrap().unwrap().name, "警衛");
    assert!(store.session_user(&token, 100).unwrap().is_none(), "到期");
    store.change_user(guard, Role::Operator, &[2], true, None).unwrap();
    assert!(store.session_user(&token, 50).unwrap().is_none(), "改權限要重新登入");
    for (role, active) in [(Role::Viewer, true), (Role::Admin, false)] {
        assert!(matches!(
            store.change_user(boss, role, &[], active, None),
            Err(Error::LastAdmin)
        ));
    }
    assert_eq!(
        store.users().unwrap().iter().find(|u| u.id == boss).unwrap().role,
        Role::Admin,
        "擋下時不能改到一半"
    );
    let key = store.add_key("看板", Role::Viewer, 0).unwrap();
    assert_eq!(store.key_user(&key, 0).unwrap().unwrap().role, Role::Viewer);
    assert!(store.key_user("", 0).unwrap().is_none());
}

#[test]
fn alarms_find_their_camera_and_hidden_ones_stay_hidden() {
    let (_f, store) = open();
    let token = store.add_device("盒子", 0).unwrap();
    let device = store.device_by_token(&token).unwrap().unwrap();
    assert!(store.device_by_token("").unwrap().is_none(), "平台自己的裝置沒有接收碼");
    assert_eq!(store.devices().unwrap().len(), 1);
    store.save_event(device, &draft("early", "3", None), 0).unwrap();
    let id = store.add_doc(&camera("門口", Some(device)), 0).unwrap();
    assert_eq!(store.adopt_events(id, device, "3").unwrap(), 1);
    store.save_event(device, &draft("late", "3", None), 0).unwrap();
    store.save_event(device, &draft("other", "4", None), 0).unwrap();
    store
        .save_event(store.own_device(), &draft("own", &id.to_string(), Some(9)), 0)
        .unwrap();
    let count = |cameras| {
        store
            .count(&Filter {
                cameras,
                ..Filter::default()
            })
            .unwrap()
    };
    assert_eq!((count(None), count(Some(vec![id])), count(Some(vec![]))), (4, 3, 0));
}

#[test]
fn notices_start_from_now_and_are_queued_once() {
    let (_f, store) = open();
    let own = store.own_device();
    store.save_event(own, &draft("old", "1", None), 0).unwrap();
    assert_eq!(store.queue_notices(0, |_| vec![7]).unwrap(), 0, "舊警報不補送");
    store.save_event(own, &draft("new", "1", None), 0).unwrap();
    assert_eq!(store.queue_notices(0, |_| vec![7, 8]).unwrap(), 2);
    assert_eq!(store.queue_notices(0, |_| vec![7, 8]).unwrap(), 0);
    assert_eq!(store.waiting_channels().unwrap(), [7, 8]);
    let first = store.waiting_notices(7).unwrap().remove(0);
    for _ in 0..5 {
        store.retry_notice(first.id, "連不上").unwrap();
    }
    let left = [7, 8].map(|c| store.waiting_notices(c).unwrap().len());
    assert_eq!(left, [0, 1], "試滿就停，不影響另一個");
}

#[test]
fn searching_scenes_by_words_and_by_meaning() {
    let (_f, store) = open();
    for (camera, caption, meaning) in [
        (1, "工人搬紙箱", [1.0, 0.0]),
        (1, "空的走道", [0.0, 1.0]),
        (2, "工人搬鐵桶", [0.9, 0.1]),
    ] {
        store
            .add_scene(camera, 100, b"\xff\xd8\xff", caption, "m", Some(&meaning))
            .unwrap();
    }
    let see = |cameras: Vec<i64>, words: &[&str]| SceneFilter {
        cameras,
        words: words.iter().map(|w| (*w).into()).collect(),
        ..SceneFilter::default()
    };
    assert_eq!(store.scenes(&see(vec![1, 2], &["工人"]), 10).unwrap().len(), 2);
    assert_eq!(store.scenes(&see(vec![1], &["工人"]), 10).unwrap().len(), 1);
    assert!(
        store.scenes(&see(vec![], &[]), 10).unwrap().is_empty(),
        "沒有權限就一筆都沒有"
    );
    let best = store.scenes_like(&see(vec![1, 2], &[]), &[1.0, 0.0], 2).unwrap();
    let names: Vec<&str> = best.iter().map(|(s, _)| s.caption.as_str()).collect();
    assert_eq!(names, ["工人搬紙箱", "工人搬鐵桶"]);
    assert!(
        store.scenes_like(&see(vec![1], &[]), &[1.0], 2).unwrap().is_empty(),
        "換過模型的舊向量不能比"
    );
}

#[test]
fn old_recordings_go_away_with_their_files() {
    let (_f, store) = open();
    for (file, end) in [("1/a.mp4", 100), ("1/b.mp4", 200)] {
        std::fs::create_dir_all(store.recording_file("1")).unwrap();
        std::fs::write(store.recording_file(file), b"x").unwrap();
        for _ in 0..2 {
            store.add_recording(1, end - 60, end, file, 1).unwrap();
        }
    }
    assert_eq!(store.recordings(1, 0, 1000).unwrap().len(), 2, "同一個檔只登記一次");
    assert_eq!(store.drop_recordings(Some(1), 150, 10).unwrap(), 1);
    assert!(!store.recording_file("1/a.mp4").exists() && store.recording_file("1/b.mp4").exists());
}
