//! 示範資料：全部是假的。影像是程式畫的灰底色塊，不是現場照片。

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use model::docs::{Order, OrderNote, OrderState};
use model::task::{Check, Compare, Direction, Entry, Objects, Point, Slot};
use model::{Camera, Dataset, Severity, Site, Status, Task, Verdict};
use serde_json::json;
use store::{Filter, Store};

use crate::Failure;

const CHANNELS: [&str; 6] = ["廠區大門", "一號產線", "二號產線", "原料倉庫", "裝卸碼頭", "鍋爐區"];
const KINDS: [&str; 12] = [
    "SafetyHelmetAlarm",
    "SafetyHelmetAlarm",
    "SafetyHelmetAlarm",
    "ReflectiveClothesDetectionAlarm",
    "ReflectiveClothesDetectionAlarm",
    "PlayMobilePhoneDetection",
    "SmokingAlarm",
    "EnterArea",
    "EnterArea",
    "ChannelBlockageDetection",
    "LiquidLeakDetection",
    "FallOverAlarm",
];
const WIDTH: u32 = 320;
const HEIGHT: u32 = 180;

/// 固定起點的亂數，每次示範都一樣。
struct Dice(u64);

impl Dice {
    fn below(&mut self, limit: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % limit
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }

    fn pick<T: Copy>(&mut self, items: &[T]) -> Option<T> {
        items.get(self.below(items.len() as u64) as usize).copied()
    }
}

/// 灰牆、深色地面，框的位置放一個色塊。
fn picture(x: f64, y: f64, w: f64, h: f64, shade: u8) -> Result<String, Failure> {
    let inside =
        |at: u32, size: u32, from: f64, length: f64| (from..from + length).contains(&(f64::from(at) / f64::from(size)));
    let pixel = |i: u32| {
        let (column, row) = (i % WIDTH, i / WIDTH);
        if inside(column, WIDTH, x, w) && inside(row, HEIGHT, y, h) {
            shade - 90
        } else if row * 10 < HEIGHT * 6 {
            shade
        } else {
            shade - 45
        }
    };
    let pixels: Vec<u8> = (0..WIDTH * HEIGHT).map(pixel).collect();
    let mut file = Vec::new();
    let mut encoder = png::Encoder::new(&mut file, WIDTH, HEIGHT);
    encoder.set_color(png::ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(BASE64_STANDARD.encode(file))
}

/// 兩個地點、六台攝影機。畫面是 ffmpeg 產生的測試圖。
fn places(store: &Store, device: i64, now: i64) -> Result<Vec<i64>, Failure> {
    let site = |name: &str, note: &str| {
        store.add_doc(
            &Site {
                name: name.into(),
                note: note.into(),
                plan: None,
            },
            now,
        )
    };
    let sites = [site("示範一廠", "產線、倉庫")?, site("示範二廠", "碼頭、鍋爐")?];
    let mut cameras = Vec::new();
    for (i, name) in CHANNELS.iter().enumerate() {
        let camera = Camera {
            name: (*name).into(),
            site: sites.get(i / 4).copied().unwrap_or_default(),
            url: format!("demo:{}", i + 1),
            active: true,
            fps: 5,
            record: i < 2,
            keep_days: 1,
            describe: 0,
            clear: false,
            device: Some(device),
            channel: (i + 1).to_string(),
            spot: Some(Point {
                x: 0.15 + 0.3 * (i % 3) as f64,
                y: 0.3 + 0.4 * (i % 4 / 3) as f64,
            }),
        };
        cameras.push(store.add_doc(&camera, now)?);
    }
    Ok(cameras)
}

fn work(store: &Store, cameras: &[i64], now: i64) -> Result<(), Failure> {
    let point = |x, y| Point { x, y };
    let person = |check, hold| {
        Entry::Objects(Objects {
            labels: vec!["person".into()],
            confidence: 0.4,
            min_height: 0.05,
            zones: Vec::new(),
            ignore: Vec::new(),
            check,
            hold,
            share: 80,
        })
    };
    let night = vec![Slot {
        days: (1..=7).collect(),
        from: 22 * 60,
        to: 6 * 60,
    }];
    let plans = [
        (
            "夜間倉庫有人",
            3,
            "進入區域",
            Severity::High,
            person(
                Check::Count {
                    compare: Compare::AtLeast,
                    count: 1,
                },
                2,
            ),
            night,
        ),
        (
            "大門人流",
            0,
            "人流",
            Severity::Low,
            person(
                Check::Cross {
                    from: point(0.1, 0.6),
                    to: point(0.9, 0.6),
                    direction: Direction::Any,
                    every: 0,
                },
                0,
            ),
            vec![],
        ),
        (
            "產線離崗",
            1,
            "離崗",
            Severity::Medium,
            person(Check::Absent, 60),
            vec![],
        ),
    ];
    for (name, at, kind, severity, entry, schedule) in plans {
        let camera = cameras.get(at).copied().ok_or("示範攝影機不夠")?;
        // 沒有模型時不能偵測，所以先停用
        let task = Task {
            name: name.into(),
            camera,
            active: false,
            kind: kind.into(),
            severity,
            entry,
            steps: vec![],
            schedule,
            cooldown: 60,
            blur: true,
        };
        store.add_doc(&task, now)?;
        if kind == "人流" {
            for hour in 0..48 {
                let busy = [
                    2, 1, 0, 0, 0, 3, 12, 48, 66, 21, 15, 30, 52, 40, 18, 16, 25, 61, 44, 20, 9, 6, 4, 3,
                ];
                let count = busy.get(hour as usize % 24).copied().unwrap_or(0);
                let at = store.midnight(store.day_hour(now).0) - 86_400 + hour * 3600;
                if at < now - 3600 {
                    store.add_crossings(
                        store.docs::<Task>()?.last().map_or(0, |t| t.id),
                        camera,
                        at,
                        count,
                        count * 4 / 5,
                    )?;
                }
            }
        }
    }
    store.add_doc(
        &Dataset {
            site: None,
            name: "安全帽".into(),
            classes: vec!["helmet".into(), "head".into(), "person".into()],
        },
        now,
    )?;
    for (title, state, note) in [
        ("碼頭通道堆貨，請清出走道", OrderState::Todo, None),
        ("鍋爐區補貼安全帽標示", OrderState::Doing, Some("標示已訂，週五到")),
        ("更換一號產線燈管", OrderState::Done, Some("已更換")),
    ] {
        let notes = note.map(|text| OrderNote {
            at: now - 3600,
            who: "示範人員".into(),
            text: text.into(),
        });
        let due = store.local(now + 3 * 86_400).format("%Y-%m-%d").to_string();
        let order = Order {
            title: title.into(),
            event: None,
            site: None,
            owner: "示範人員".into(),
            due: Some(due),
            state,
            notes: notes.into_iter().collect(),
        };
        store.add_doc(&order, now)?;
    }
    Ok(())
}

pub fn fill(store: &Store, now: i64) -> Result<(), Failure> {
    if !store.docs::<Site>()?.is_empty() {
        return Ok(());
    }
    store.add_device("示範裝置", now)?;
    let device = store
        .devices()?
        .iter()
        .find(|d| d.name == "示範裝置")
        .map(|d| d.id)
        .ok_or("示範裝置沒有建立")?;
    let unknown = r#"{"示範":"少了必要欄位的上報"}"#;
    store.save_pending(device, &["沒有警報類型".to_owned()], unknown, now - 1800)?;
    let cameras = places(store, device, now)?;
    work(store, &cameras, now)?;
    let mut dice = Dice(20_261_225);
    for i in 0..240 {
        // 越近的日子越多；白天比晚上多
        let day = dice.below(7).min(dice.below(7)) as i64;
        let hour = if dice.chance(80) {
            8 + dice.below(10)
        } else {
            dice.below(24)
        } as i64;
        let at = store.midnight(store.day_hour(now).0) - day * 86_400 + hour * 3600 + dice.below(3600) as i64;
        let at = if at > now - 60 { at - 86_400 } else { at };
        let (x, y) = (0.1 + dice.below(50) as f64 / 100.0, 0.2 + dice.below(25) as f64 / 100.0);
        let place = dice.below(CHANNELS.len() as u64) as usize;
        let alarm = json!({
            "alarm_id": format!("demo-{i}"), "algo_model": dice.pick(&KINDS), "channel_id": place + 1, "channel_name": CHANNELS.get(place),
            "capture_time": at, "BigImageData": picture(x, y, 0.14, 0.42, 150 + dice.below(50) as u8)?,
            "boxes": [{"x": x, "y": y, "w": 0.14, "h": 0.42}],
        });
        ingest::receive(store, device, alarm.to_string().as_bytes(), at + 2)?;
    }
    ingest::receive(store, device, br#"{"EventType":"Heartbeat","SerialNo":"DEMO"}"#, now)?;
    for e in store.events(&Filter::default(), 1000, None)? {
        let real = dice.chance(70);
        let seen = match (dice.chance(10), dice.chance(90) == real) {
            (true, _) => Verdict::Unsure,
            (false, true) => Verdict::Supported,
            (false, false) => Verdict::Rejected,
        };
        store.set_verdict(e.id, seen, "示範資料，不是真的 AI 判斷", "", "示範")?;
        if dice.chance(75) && now - e.happened_at > 7200 {
            let status = if real { Status::Confirmed } else { Status::FalseAlarm };
            store.handle(
                e.id,
                Status::Open,
                status,
                "示範人員",
                "",
                e.received_at + 120 + dice.below(6900) as i64,
            )?;
        }
    }
    Ok(())
}
