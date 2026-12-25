//! 只匯出審核通過的。一份壓縮檔同時放 YOLO 和 COCO 兩種格式。

use std::fs::File;
use std::io::Write;
use std::path::Path;

use model::Dataset;
use serde_json::json;
use store::{Sample, Store, Wanted};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::Error;

/// 由影像內容決定放哪一邊，所以重匯出、再加新圖，舊的都不會換邊。
fn is_validation(image: &str) -> bool {
    image
        .get(..2)
        .and_then(|h| u8::from_str_radix(h, 16).ok())
        .is_some_and(|n| n < 51)
}

/// 每張放不放進（訓練, 驗證）。兩邊都至少要有一張，訓練工具才打得開；只有一張就兩邊都放。
pub fn split(samples: &[Sample]) -> Vec<(bool, bool)> {
    let mut sides: Vec<(bool, bool)> = samples
        .iter()
        .map(|s| (!is_validation(&s.image), is_validation(&s.image)))
        .collect();
    let order = || samples.iter().enumerate();
    // 缺一邊時，挪雜湊最靠近那一邊的一張過去
    let moved = if sides.iter().all(|(train, _)| *train) {
        order()
            .min_by_key(|(_, s)| &s.image)
            .map(|(i, _)| (i, (samples.len() == 1, true)))
    } else if sides.iter().all(|(_, validation)| *validation) {
        order()
            .max_by_key(|(_, s)| &s.image)
            .map(|(i, _)| (i, (true, samples.len() == 1)))
    } else {
        None
    };
    if let Some((i, side)) = moved
        && let Some(slot) = sides.get_mut(i)
    {
        *slot = side;
    }
    sides
}

pub fn approved(store: &Store, dataset: i64) -> Result<Vec<Sample>, Error> {
    let wanted = Wanted {
        state: "approved".into(),
        ..Wanted::default()
    };
    let all = store.samples(dataset, &wanted, 0, 1_000_000)?;
    if all.is_empty() { Err(Error::Empty) } else { Ok(all) }
}

/// 每一個要寫的檔：路徑和內容。影像一張一張讀，不整批放進記憶體。
fn each(
    store: &Store,
    dataset: i64,
    about: &Dataset,
    mut write: impl FnMut(&str, &[u8]) -> Result<(), Error>,
) -> Result<(), Error> {
    let samples = approved(store, dataset)?;
    let class = |name: &str| about.classes.iter().position(|c| c == name);
    let mut coco = [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())];
    let mut next = 0;
    let parts = samples
        .iter()
        .zip(split(&samples))
        .flat_map(|(s, (train, validation))| {
            let both = [(train, "train", false), (validation, "val", true)];
            both.into_iter()
                .filter(|(goes, ..)| *goes)
                .map(move |(_, part, validation)| (s, part, validation))
        });
    for (s, part, validation) in parts {
        let stem = s.image.split('.').next().unwrap_or(&s.image);
        write(
            &format!("images/{part}/{}", s.image),
            &std::fs::read(store.image_file(&s.image))?,
        )?;
        let mut lines = String::new();
        let [train, val] = &mut coco;
        let (images, boxes) = if validation { val } else { train };
        images.push(json!({"id": s.id, "file_name": s.image, "width": s.width, "height": s.height}));
        for b in &s.boxes {
            let Some(id) = class(&b.class) else { continue };
            let a = b.area;
            lines.push_str(&format!(
                "{id} {:.6} {:.6} {:.6} {:.6}\n",
                a.x + a.w / 2.0,
                a.y + a.h / 2.0,
                a.w,
                a.h
            ));
            next += 1;
            let (wide, high) = (f64::from(s.width), f64::from(s.height));
            let pixels = [a.x * wide, a.y * high, a.w * wide, a.h * high];
            boxes.push(json!({"id": next, "image_id": s.id, "category_id": id + 1, "bbox": pixels, "area": a.w * wide * a.h * high, "iscrowd": 0}));
        }
        write(&format!("labels/{part}/{stem}.txt"), lines.as_bytes())?;
    }
    let categories: Vec<_> = about
        .classes
        .iter()
        .enumerate()
        .map(|(i, c)| json!({"id": i + 1, "name": c}))
        .collect();
    for (part, (images, boxes)) in ["train", "val"].iter().zip(coco) {
        let whole = json!({"images": images, "annotations": boxes, "categories": categories});
        write(&format!("coco_{part}.json"), &serde_json::to_vec(&whole)?)?;
    }
    // JSON 也是合法的 YAML
    let about = json!({"train": "images/train", "val": "images/val", "names": about.classes});
    write("data.yaml", &serde_json::to_vec_pretty(&about)?)
}

pub fn zipped(store: &Store, dataset: i64, about: &Dataset, target: &Path) -> Result<(), Error> {
    let mut zip = ZipWriter::new(File::create(target)?);
    each(store, dataset, about, |name, data| {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )?;
        Ok(zip.write_all(data)?)
    })?;
    zip.finish()?;
    Ok(())
}

pub fn folder(store: &Store, dataset: i64, about: &Dataset, target: &Path) -> Result<(), Error> {
    each(store, dataset, about, |name, data| {
        let path = target.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Ok(std::fs::write(path, data)?)
    })
}
