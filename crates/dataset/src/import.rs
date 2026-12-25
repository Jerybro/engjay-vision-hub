//! 匯入別處標好的資料：一個壓縮檔，裡面是 YOLO 或 COCO 格式。
//! 只在記憶體裡一張一張讀，不照壓縮檔裡的檔名寫到硬碟。

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Read, Seek};

use model::Area;
use serde::Deserialize;
use store::Label;
use zip::ZipArchive;

use crate::Error;

const MOST_FILES: usize = 100_000;
const PICTURE: u64 = 24 * 1024 * 1024;
const WORDS: u64 = 200 * 1024 * 1024;

fn wrong(text: impl Into<String>) -> Error {
    Error::Import(text.into())
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Names {
    List(Vec<String>),
    Numbered(BTreeMap<usize, String>),
}

#[derive(Deserialize)]
struct Yolo {
    names: Names,
}

#[derive(Deserialize)]
struct Coco {
    images: Vec<CocoImage>,
    annotations: Vec<CocoBox>,
    categories: Vec<CocoClass>,
}
#[derive(Deserialize)]
struct CocoImage {
    id: i64,
    file_name: String,
    width: f64,
    height: f64,
}
#[derive(Deserialize)]
struct CocoBox {
    image_id: i64,
    category_id: i64,
    bbox: [f64; 4],
}
#[derive(Deserialize)]
struct CocoClass {
    id: i64,
    name: String,
}

/// 一個還沒讀影像的壓縮檔：哪些影像、各有哪些框。
pub struct Import<R> {
    zip: ZipArchive<R>,
    /// 影像在壓縮檔裡的位置 → 框
    pictures: Vec<(usize, Vec<Label>)>,
    /// 標註用到的類別
    pub classes: BTreeSet<String>,
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn stem(path: &str) -> &str {
    path.rsplit_once('.').map_or(path, |(s, _)| s)
}

fn is_picture(path: &str) -> bool {
    let end = path.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    ["jpg", "jpeg", "png"].contains(&end.as_str())
}

/// 靠邊的框常因四捨五入超出一點點，收進畫面裡；完全在外面的不要。
fn label(class: &str, x: f64, y: f64, w: f64, h: f64) -> Option<Label> {
    let (left, top) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
    let (w, h) = ((x + w).clamp(0.0, 1.0) - left, (y + h).clamp(0.0, 1.0) - top);
    (w > 0.0 && h > 0.0).then(|| Label {
        class: class.to_owned(),
        area: Area { x: left, y: top, w, h },
    })
}

/// 一行是「類別 中心x 中心y 寬 高」。
fn yolo_line(line: &str, classes: &BTreeMap<usize, String>) -> Option<Option<Label>> {
    let mut parts = line.split_whitespace();
    let class = classes.get(&parts.next()?.parse().ok()?)?;
    let numbers: Vec<f64> = parts.map(str::parse).collect::<Result<_, _>>().ok()?;
    let &[x, y, w, h] = numbers.as_slice() else {
        return None;
    };
    numbers
        .iter()
        .all(|n| n.is_finite())
        .then(|| label(class, x - w / 2.0, y - h / 2.0, w, h))
}

impl<R: Read + Seek> Import<R> {
    pub fn open(source: R) -> Result<Self, Error> {
        let mut zip = ZipArchive::new(source)?;
        if zip.len() > MOST_FILES {
            return Err(wrong(format!("壓縮檔裡超過 {MOST_FILES} 個檔案")));
        }
        let mut files = Vec::new();
        for at in 0..zip.len() {
            let name = name_of(&zip, at)?;
            if !name.ends_with('/') && !name.contains("__MACOSX") {
                files.push((at, name));
            }
        }
        let of = |end: &'static str| files.iter().filter(move |(_, n)| n.to_ascii_lowercase().ends_with(end));
        let mut boxes: HashMap<usize, Vec<Label>> = HashMap::new();
        if let Some((at, _)) = of(".yaml").chain(of(".yml")).next() {
            let Yolo { names } = serde_yaml_ng::from_slice(&read(&mut zip, *at, WORDS)?)
                .map_err(|e| wrong(format!("data.yaml 看不懂：{e}")))?;
            let classes: BTreeMap<usize, String> = match names {
                Names::List(all) => all.into_iter().enumerate().collect(),
                Names::Numbered(all) => all,
            };
            let texts: HashMap<String, usize> = of(".txt").map(|(i, n)| (stem(n).to_owned(), *i)).collect();
            for (at, name) in files.iter().filter(|(_, n)| is_picture(n)) {
                // images/train/a.jpg 的標註在 labels/train/a.txt；也收放在同一個資料夾的
                let place = stem(name);
                let beside = place.rsplit_once("images/").map(|(a, b)| format!("{a}labels/{b}"));
                let text = beside.and_then(|b| texts.get(&b)).or_else(|| texts.get(place));
                let mut found = Vec::new();
                if let Some(text) = text {
                    let text = String::from_utf8(read(&mut zip, *text, WORDS)?)
                        .map_err(|e| wrong(format!("{name} 的標註不是文字：{e}")))?;
                    for line in text.lines().filter(|l| !l.trim().is_empty()) {
                        let one = yolo_line(line, &classes)
                            .ok_or_else(|| wrong(format!("{name} 的標註看不懂（只收方框）：{line}")))?;
                        found.extend(one);
                    }
                }
                boxes.insert(*at, found);
            }
        } else {
            let lists: Vec<usize> = of(".json").map(|(i, _)| *i).collect();
            for at in lists {
                let coco: Coco = serde_json::from_slice(&read(&mut zip, at, WORDS)?)
                    .map_err(|e| wrong(format!("COCO 標註看不懂：{e}")))?;
                collect(&coco, &files, &mut boxes)?;
            }
        }
        if boxes.is_empty() {
            return Err(wrong(
                "找不到標註；要有 YOLO 的 data.yaml，或 COCO 的 .json，和影像放在同一個壓縮檔",
            ));
        }
        let classes = boxes.values().flatten().map(|b| b.class.clone()).collect();
        let mut pictures: Vec<_> = boxes.into_iter().collect();
        pictures.sort_by_key(|(at, _)| *at);
        Ok(Self { zip, pictures, classes })
    }

    /// 一張一張交出去：（檔名, 影像內容, 框）。
    pub fn each<E: From<Error>>(
        mut self,
        mut take: impl FnMut(&str, &[u8], Vec<Label>) -> Result<(), E>,
    ) -> Result<(), E> {
        for (at, boxes) in self.pictures {
            let name = name_of(&self.zip, at)?;
            take(file_name(&name), &read(&mut self.zip, at, PICTURE)?, boxes)?;
        }
        Ok(())
    }
}

fn name_of<R: Read + Seek>(zip: &ZipArchive<R>, at: usize) -> Result<String, Error> {
    let name = zip.name_for_index(at).ok_or_else(|| wrong("壓縮檔的清單不完整"))?;
    Ok(name?.into_owned())
}

fn read<R: Read + Seek>(zip: &mut ZipArchive<R>, at: usize, most: u64) -> Result<Vec<u8>, Error> {
    let name = name_of(zip, at)?;
    let file = zip.by_index(at)?;
    let mut data = Vec::new();
    // 不信檔頭寫的大小，實際解出來超過就停
    file.take(most + 1).read_to_end(&mut data)?;
    if data.len() as u64 > most {
        return Err(wrong(format!("{name} 太大")));
    }
    Ok(data)
}

fn collect(coco: &Coco, files: &[(usize, String)], boxes: &mut HashMap<usize, Vec<Label>>) -> Result<(), Error> {
    let mut by_name: HashMap<&str, Vec<(usize, &str)>> = HashMap::new();
    for (at, path) in files.iter().filter(|(_, n)| is_picture(n)) {
        by_name.entry(file_name(path)).or_default().push((*at, path));
    }
    let classes: HashMap<i64, &str> = coco.categories.iter().map(|c| (c.id, c.name.as_str())).collect();
    let mut images = HashMap::new();
    for image in &coco.images {
        let same = by_name.get(file_name(&image.file_name)).map_or(&[][..], Vec::as_slice);
        let at = match same {
            [] => return Err(wrong(format!("壓縮檔裡沒有 {}", image.file_name))),
            [(at, _)] => *at,
            // 不同資料夾有同名的，要連資料夾一起對
            many => many
                .iter()
                .find(|(_, path)| path.ends_with(&image.file_name))
                .map(|(at, _)| *at)
                .ok_or_else(|| wrong(format!("有好幾個 {}，不知道是哪一個", image.file_name)))?,
        };
        if !(image.width > 0.0 && image.height > 0.0) {
            return Err(wrong(format!("{} 沒有寫寬高", image.file_name)));
        }
        images.insert(image.id, (at, image));
        boxes.entry(at).or_default();
    }
    for b in &coco.annotations {
        let (Some((at, image)), Some(class)) = (images.get(&b.image_id), classes.get(&b.category_id)) else {
            return Err(wrong("有標註對不到影像或類別"));
        };
        let [x, y, w, h] = b.bbox;
        let one = label(
            class,
            x / image.width,
            y / image.height,
            w / image.width,
            h / image.height,
        );
        boxes.entry(*at).or_default().extend(one);
    }
    Ok(())
}
