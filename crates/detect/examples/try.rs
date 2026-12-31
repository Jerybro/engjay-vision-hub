//! 實測用：try <onnxruntime 檔> <模型> <類別 JSON> <圖片>，印出裝置、找到什麼、每張花多久。
#![expect(clippy::print_stdout, reason = "結果就是印出來看")]

use std::path::PathBuf;
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [library, model, classes, picture] = args.as_slice() else {
        return Err("要 4 個參數".into());
    };
    detect::load_runtime(library)?;
    let classes: Vec<String> = serde_json::from_slice(&std::fs::read(classes)?)?;
    let detector = detect::Detector::open(model, &classes)?;
    let picture = image::open(picture)?;
    let found = detector.find(&picture, 0.35)?;
    let started = Instant::now();
    for _ in 0..20 {
        detector.find(&picture, 0.35)?;
    }
    println!(
        "{}：{:.1} 毫秒／張",
        detector.device,
        started.elapsed().as_secs_f64() * 50.0
    );
    for f in found {
        println!("{} {:.2} {:?}", f.label, f.score, f.area);
    }
    Ok(())
}
