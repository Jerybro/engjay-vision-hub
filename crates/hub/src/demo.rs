//! 示範資料：全部是假的。影像是程式畫的灰底色塊，不是現場照片。

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use model::{Status, Verdict};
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

pub fn fill(store: &Store, now: i64) -> Result<(), Failure> {
    if !store.devices()?.is_empty() {
        return Ok(());
    }
    store.add_device("示範裝置", now)?;
    let device = store.devices()?.first().map(|d| d.id).ok_or("示範裝置沒有建立")?;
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
