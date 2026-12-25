//! 看懂模型的輸出。支援 YOLO 常見的兩種：每個候選框一欄的 [1, 4+類別, N]，和已經挑好的 [1, N, 6]。

use model::Area;
use rules::{Found, overlap};

/// 縮放後的畫面放在模型輸入的哪裡。
pub struct Place {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// 左上右下，單位是模型輸入的像素。
pub struct Raw {
    pub corners: [f64; 4],
    pub score: f32,
    pub class: usize,
}

pub fn read(shape: &[i64], data: &[f32], classes: usize, least: f32) -> Result<Vec<Raw>, String> {
    let at = |i: usize| data.get(i).copied().unwrap_or_default();
    match shape {
        [1, rows, 6] if *rows as usize != classes + 4 || classes == 2 && *rows > 6 => Ok((0..*rows as usize)
            .map(|r| r * 6)
            .filter(|r| at(r + 4) >= least)
            .map(|r| Raw {
                corners: [at(r), at(r + 1), at(r + 2), at(r + 3)].map(f64::from),
                score: at(r + 4),
                class: at(r + 5).max(0.0) as usize,
            })
            .collect()),
        [1, fields, count] if *fields as usize == classes + 4 => {
            let count = *count as usize;
            let mut found = Vec::new();
            for i in 0..count {
                let best = (0..classes)
                    .map(|c| (c, at((4 + c) * count + i)))
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                if let Some((class, score)) = best.filter(|(_, score)| *score >= least) {
                    let [x, y, w, h] = [0, 1, 2, 3].map(|f| f64::from(at(f * count + i)));
                    found.push(Raw {
                        corners: [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0],
                        score,
                        class,
                    });
                }
            }
            Ok(found)
        }
        other => Err(format!(
            "看不懂輸出 {other:?}；類別有 {classes} 個，應該是 [1, {}, N] 或 [1, N, 6]",
            classes + 4
        )),
    }
}

const SAME: f64 = 0.5;

/// 換回畫面的 0–1 座標，同一種東西重疊的只留最有把握的。
pub fn settle(mut raw: Vec<Raw>, place: &Place, classes: &[String]) -> Vec<Found> {
    raw.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Found> = Vec::new();
    for one in raw.into_iter().take(3000) {
        let Some(label) = classes.get(one.class) else { continue };
        let [x1, y1, x2, y2] = one.corners;
        let (across, down) = (
            |v: f64| ((v - place.left) / place.width).clamp(0.0, 1.0),
            |v: f64| ((v - place.top) / place.height).clamp(0.0, 1.0),
        );
        let area = Area {
            x: across(x1),
            y: down(y1),
            w: across(x2) - across(x1),
            h: down(y2) - down(y1),
        };
        if area.w > 0.0 && area.h > 0.0 && !kept.iter().any(|k| k.label == *label && overlap(&k.area, &area) > SAME) {
            kept.push(Found {
                label: label.clone(),
                score: one.score,
                area,
            });
        }
        if kept.len() >= 300 {
            break;
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::{Place, read, settle};

    #[test]
    fn both_layouts_give_the_same_box() {
        let classes = ["person".to_owned(), "car".to_owned(), "dog".to_owned()];
        // 輸入 640×640，畫面是 1280×720 縮成 640×360 放中間（上下各留 140）
        let place = Place {
            left: 0.0,
            top: 140.0,
            width: 640.0,
            height: 360.0,
        };
        // 兩個候選框，第二個和第一個幾乎重疊
        let columns = [
            [160.0, 162.0],
            [320.0, 320.0],
            [64.0, 64.0],
            [180.0, 180.0],
            [0.1, 0.0],
            [0.9, 0.8],
            [0.0, 0.0],
        ]
        .concat();
        let a = settle(read(&[1, 7, 2], &columns, 3, 0.5).unwrap(), &place, &classes);
        let b = settle(
            read(&[1, 1, 6], &[128.0, 230.0, 192.0, 410.0, 0.9, 1.0], 3, 0.5).unwrap(),
            &place,
            &classes,
        );
        assert_eq!(a, b);
        assert_eq!(a.len(), 1);
        let area = a.first().unwrap().area;
        assert!((area.x - 0.2).abs() < 1e-9 && (area.y - 0.25).abs() < 1e-9 && (area.h - 0.5).abs() < 1e-9);
        assert!(read(&[1, 84, 8400], &[], 3, 0.5).is_err(), "類別數對不上要說，不能硬讀");
    }
}
