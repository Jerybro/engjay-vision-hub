#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]
//! 別的工具匯出的標註要讀得進來，壞掉的要說清楚。

use std::io::{Cursor, Write};

use dataset::{Error, Import};
use store::Label;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

type Taken = Vec<(String, Vec<u8>, Vec<Label>)>;

fn pack(files: &[(&str, &str)]) -> Cursor<Vec<u8>> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in files {
        // 大部分工具匯出的都是壓縮過的
        let how = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file(*name, how).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap()
}

fn open(files: &[(&str, &str)]) -> Result<(Vec<String>, Taken), Error> {
    let import = Import::open(pack(files))?;
    let classes = import.classes.iter().cloned().collect();
    let mut all = Vec::new();
    import.each(|name, data, boxes| {
        all.push((name.to_owned(), data.to_vec(), boxes));
        Ok::<_, Error>(())
    })?;
    Ok((classes, all))
}

fn numbers(b: &Label) -> [f64; 4] {
    [b.area.x, b.area.y, b.area.w, b.area.h].map(|v| (v * 1000.0).round() / 1000.0)
}

#[test]
fn yolo_with_either_kind_of_names() {
    for names in ["names: [helmet, head]", "names:\n  0: helmet\n  1: head\n"] {
        let (classes, all) = open(&[
            ("set/data.yaml", &format!("train: images/train\nnc: 2\n{names}")),
            ("set/images/train/a.jpg", "圖 a"),
            ("set/labels/train/a.txt", "1 0.5 0.5 0.2 0.4\n0 0.95 0.5 0.2 0.2\n"),
            ("set/images/train/b.jpg", "圖 b"),
        ])
        .unwrap();
        assert_eq!(classes, ["head", "helmet"]);
        assert_eq!((all[0].0.as_str(), all[0].1.as_slice()), ("a.jpg", "圖 a".as_bytes()));
        assert_eq!(numbers(&all[0].2[0]), [0.4, 0.3, 0.2, 0.4]);
        assert_eq!(numbers(&all[0].2[1]), [0.85, 0.4, 0.15, 0.2], "超出畫面的部分切掉");
        assert!(all[1].2.is_empty(), "沒有標註檔的是空白影像");
    }
}

#[test]
fn coco() {
    let list = r#"{"images":[{"id":7,"file_name":"a.jpg","width":200,"height":100}],
        "annotations":[{"id":1,"image_id":7,"category_id":3,"bbox":[20,10,40,50]}],"categories":[{"id":3,"name":"person"}]}"#;
    let (classes, all) = open(&[("annotations/x.json", list), ("train/a.jpg", "圖")]).unwrap();
    assert_eq!(classes, ["person"]);
    assert_eq!(numbers(&all[0].2[0]), [0.1, 0.1, 0.2, 0.5]);
}

#[test]
fn problems_are_explained() {
    let yaml = ("data.yaml", "names: [a]");
    for (files, expected) in [
        (vec![("a.jpg", "x")], "找不到標註"),
        (vec![yaml, ("a.jpg", "x"), ("a.txt", "5 0.5 0.5 0.1 0.1")], "看不懂"),
        (
            vec![yaml, ("a.jpg", "x"), ("a.txt", "0 0.1 0.1 0.2 0.1 0.2 0.2")],
            "只收方框",
        ),
        (vec![("data.yaml", "names: 5"), ("a.jpg", "x")], "data.yaml"),
        (
            vec![(
                "x.json",
                r#"{"images":[{"id":1,"file_name":"no.jpg","width":1,"height":1}],"annotations":[],"categories":[]}"#,
            )],
            "沒有 no.jpg",
        ),
    ] {
        let problem = open(&files).unwrap_err().to_string();
        assert!(problem.contains(expected), "{problem}");
    }
}
