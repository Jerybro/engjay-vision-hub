//! 匯出給訓練工具、接訓練程式的輸出。
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use std::sync::Arc;
use std::time::Duration;

use dataset::Trainer;
use model::{Area, Dataset};
use store::{Label, NewSample, Store, Wanted};

fn with(count: u8) -> (tempfile::TempDir, Arc<Store>, i64, Dataset) {
    let folder = tempfile::tempdir().unwrap();
    let store = Arc::new(Store::open(folder.path(), chrono_tz::Asia::Taipei).unwrap());
    let about: Dataset = serde_json::from_value(serde_json::json!({"name": "集", "classes": ["person"]})).unwrap();
    let id = store.add_doc(&about, 0).unwrap();
    for i in 0..count {
        let mut picture = Vec::new();
        image::RgbImage::from_pixel(64, 32, image::Rgb([i.wrapping_mul(20); 3]))
            .write_to(&mut std::io::Cursor::new(&mut picture), image::ImageFormat::Jpeg)
            .unwrap();
        let boxes = [Label {
            class: "person".into(),
            area: Area {
                x: 0.1,
                y: 0.1,
                w: 0.2,
                h: 0.5,
            },
        }];
        let new = NewSample {
            data: &picture,
            size: (64, 32),
            quality: "",
            boxes: &boxes,
        };
        store.add_sample(id, &new, "我", 0).unwrap();
    }
    for s in store.samples(id, &Wanted::default(), 0, 1000).unwrap() {
        store
            .label_sample(s.id, &s.state, "approved", &s.boxes, "我", 0)
            .unwrap();
    }
    (folder, store, id, about)
}

/// 繁體中文 Windows 上，程式被導到管線時預設用 cp950 輸出（Python 的 print、cmd 的訊息都是）。
#[test]
fn a_trainer_that_prints_big5_still_works() {
    let (folder, store, id, about) = with(1);
    let script = folder.path().join("train.py");
    std::fs::write(
        &script,
        "import sys, time\n\
         out = sys.stdout.buffer\n\
         out.write('開始訓練\\n'.encode('cp950')); out.flush(); time.sleep(0.5)\n\
         for i in range(20):\n    out.write(b'epoch %d\\n' % i); out.flush(); time.sleep(0.02)\n\
         open(sys.argv[2], 'wb').write(b'onnx')\n",
    )
    .unwrap();
    let trainer = Trainer::new(vec!["python".into(), script.to_string_lossy().into_owned()]);
    trainer
        .start(Arc::clone(&store), id, about, "新模型".into(), 1)
        .unwrap();
    while trainer.state().running {
        std::thread::sleep(Duration::from_millis(50));
    }
    let state = trainer.state();
    assert!(
        state.model.is_some(),
        "訓練程式本身沒問題，平台卻說：{:?}，紀錄 {:?}",
        state.problem,
        state.log
    );
    assert!(state.log.iter().any(|l| l.contains("epoch 19")), "紀錄 {:?}", state.log);
}

/// data.yaml 寫 val: images/val，匯出就要有這個資料夾，不然訓練工具一開始就停。
#[test]
fn an_export_always_has_something_to_validate_on() {
    let bad: Vec<u8> = (1..=10)
        .filter(|count| {
            let (folder, store, id, about) = with(*count);
            let target = folder.path().join("out");
            dataset::folder(&store, id, &about, &target).unwrap();
            !target.join("images/val").is_dir() || !target.join("images/train").is_dir()
        })
        .collect();
    assert!(
        bad.is_empty(),
        "資料集有這些張數時，data.yaml 指到的資料夾不存在：{bad:?}"
    );
}
