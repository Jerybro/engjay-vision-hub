//! 模型在審核通過的影像上準不準。框重疊一半以上、類別相同才算對。

use detect::Detector;
use model::{Area, Dataset};
use rules::overlap;
use serde::Serialize;
use store::{Label, Store};

use crate::Error;
use crate::export::{approved, split};

/// 平常用的門檻，算查準、查全用
const USUAL: f32 = 0.35;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ClassScore {
    pub name: String,
    pub truth: usize,
    /// 找到的裡面有幾成是對的；沒找到任何東西就沒有
    pub precision: Option<f64>,
    /// 該找到的找到幾成
    pub recall: Option<f64>,
    /// 各種門檻下的平均查準率（AP50）
    pub average: Option<f64>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Score {
    pub images: usize,
    /// 只用驗證那一份量；太少時會用全部，這時分數會偏高
    pub validation_only: bool,
    pub mean_average: Option<f64>,
    pub classes: Vec<ClassScore>,
}

/// 一張圖上某一類的（信心, 對不對），和應該有幾個。
pub fn compare(truth: &[Area], found: &[(f32, Area)]) -> Vec<(f32, bool)> {
    let mut order: Vec<&(f32, Area)> = found.iter().collect();
    order.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut taken = vec![false; truth.len()];
    order
        .into_iter()
        .map(|(score, area)| {
            let free = truth.iter().enumerate().filter(|(i, _)| taken.get(*i) == Some(&false));
            let best = free
                .map(|(i, t)| (i, overlap(t, area)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .filter(|(_, o)| *o >= 0.5);
            if let Some(slot) = best.and_then(|(i, _)| taken.get_mut(i)) {
                *slot = true;
            }
            (*score, best.is_some())
        })
        .collect()
}

pub fn class_score(name: &str, truth: usize, mut hits: Vec<(f32, bool)>) -> ClassScore {
    hits.sort_by(|a, b| b.0.total_cmp(&a.0));
    let usual: Vec<bool> = hits.iter().filter(|(s, _)| *s >= USUAL).map(|(_, ok)| *ok).collect();
    let right = usual.iter().filter(|ok| **ok).count() as f64;
    let mut curve = Vec::new(); // (查全, 查準)
    let mut good = 0.0;
    for (i, (_, ok)) in hits.iter().enumerate() {
        good += f64::from(u8::from(*ok));
        curve.push((good / truth.max(1) as f64, good / (i + 1) as f64));
    }
    let (mut area, mut best, mut upper) = (0.0, 0.0f64, curve.last().map_or(0.0, |c| c.0));
    for (recall, precision) in curve.iter().rev() {
        area += (upper - recall) * best;
        (best, upper) = (best.max(*precision), *recall);
    }
    area += upper * best;
    ClassScore {
        name: name.to_owned(),
        truth,
        precision: (!usual.is_empty()).then(|| right / usual.len() as f64),
        recall: (truth > 0).then(|| right / truth as f64),
        average: (truth > 0).then_some(area),
    }
}

type Marks = (usize, Vec<(f32, bool)>);

/// 只算資料集要標的類別：沒要標的，模型找到也不算錯；要標但模型不認得的，算沒找到。
fn tally(classes: &[String], truth: &[Label], found: &[(String, f32, Area)], all: &mut [Marks]) {
    for (class, (count, marks)) in classes.iter().zip(all) {
        let truth: Vec<Area> = truth.iter().filter(|b| b.class == *class).map(|b| b.area).collect();
        let mine: Vec<(f32, Area)> = found.iter().filter(|f| f.0 == *class).map(|f| (f.1, f.2)).collect();
        *count += truth.len();
        marks.extend(compare(&truth, &mine));
    }
}

pub fn measure(store: &Store, dataset: i64, detector: &Detector) -> Result<Score, Error> {
    let wanted = store.doc::<Dataset>(dataset)?.body.classes;
    let all = approved(store, dataset)?;
    let validation: Vec<_> = all
        .iter()
        .zip(split(&all))
        .filter(|(_, (_, validation))| *validation)
        .map(|(s, _)| s.clone())
        .collect();
    let validation_only = validation.len() >= 10;
    let samples = if validation_only { validation } else { all };
    let mut hits = vec![(0, Vec::new()); wanted.len()];
    for s in &samples {
        let picture = image::open(store.image_file(&s.image)).map_err(detect::Error::from)?;
        let found: Vec<_> = detector
            .find(&picture, 0.02)?
            .into_iter()
            .map(|f| (f.label, f.score, f.area))
            .collect();
        tally(&wanted, &s.boxes, &found, &mut hits);
    }
    let classes: Vec<ClassScore> = wanted
        .iter()
        .zip(hits)
        .filter(|(_, (count, marks))| *count > 0 || !marks.is_empty())
        .map(|(name, (count, marks))| class_score(name, count, marks))
        .collect();
    let averages: Vec<f64> = classes.iter().filter_map(|c| c.average).collect();
    let mean_average = (!averages.is_empty()).then(|| averages.iter().sum::<f64>() / averages.len() as f64);
    Ok(Score {
        images: samples.len(),
        validation_only,
        mean_average,
        classes,
    })
}

#[cfg(test)]
mod tests {
    use model::Area;
    use store::Label;

    use super::{class_score, compare, tally};

    #[test]
    fn known_answers() {
        let a = Area {
            x: 0.1,
            y: 0.1,
            w: 0.2,
            h: 0.2,
        };
        let far = Area {
            x: 0.7,
            y: 0.7,
            w: 0.2,
            h: 0.2,
        };
        // 同一個東西被框兩次，第二次算錯
        assert_eq!(compare(&[a], &[(0.6, a), (0.9, a)]), [(0.9, true), (0.6, false)]);
        assert_eq!(compare(&[a], &[(0.9, far)]), [(0.9, false)]);
        // 兩個該找到，信心由高到低是 對、錯、對：面積 = 0.5×1 + 0.5×(2/3)
        let s = class_score("人", 2, vec![(0.9, true), (0.8, false), (0.7, true)]);
        assert!((s.average.unwrap() - (0.5 + 1.0 / 3.0)).abs() < 1e-9, "{s:?}");
        assert!((s.precision.unwrap() - 2.0 / 3.0).abs() < 1e-9 && s.recall == Some(1.0));
        let none = class_score("人", 0, vec![]);
        assert_eq!((none.precision, none.recall, none.average), (None, None, None));
        assert_eq!(class_score("人", 3, vec![]).average, Some(0.0));
    }

    #[test]
    fn only_the_classes_of_the_dataset_count() {
        let a = Area {
            x: 0.1,
            y: 0.1,
            w: 0.2,
            h: 0.2,
        };
        let labeled = |class: &str| Label {
            class: class.into(),
            area: a,
        };
        let classes = ["人".to_owned(), "安全帽".to_owned()];
        let mut all = vec![(0, Vec::new()); 2];
        let found = [("人".to_owned(), 0.9, a), ("公車".to_owned(), 0.9, a)];
        tally(&classes, &[labeled("人"), labeled("安全帽")], &found, &mut all);
        assert_eq!(all, [(1, vec![(0.9, true)]), (1, vec![])], "公車不算錯，安全帽算漏掉");
    }
}
