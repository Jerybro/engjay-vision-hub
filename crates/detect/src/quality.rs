//! 畫面看不看得清楚：太暗、太亮、沒有內容、太模糊。只用算的，不用模型。

use image::DynamicImage;
use image::imageops::FilterType;

const WIDE: u32 = 320;
const DARK: f64 = 20.0;
const BRIGHT: f64 = 240.0;
/// 明暗幾乎一樣，像被布或手擋住
const FLAT: f64 = 5.0;
/// 細節占明暗變化的比例；清楚的照片在 0.18 以上，嚴重模糊的在 0.08 以下
const SOFT: f64 = 0.08;

fn spread(values: impl Iterator<Item = f64> + Clone) -> (f64, f64) {
    let count = values.clone().count().max(1) as f64;
    let mean = values.clone().sum::<f64>() / count;
    let square = values.map(|v| (v - mean).powi(2)).sum::<f64>() / count;
    (mean, square.sqrt())
}

/// 有問題就回傳說明，沒問題是 None。
pub fn judge(picture: &DynamicImage) -> Option<&'static str> {
    let high = (picture.height() * WIDE / picture.width().max(1)).max(3);
    let small = picture.resize_exact(WIDE, high, FilterType::Triangle).into_luma8();
    let (mean, contrast) = spread(small.pixels().map(|p| f64::from(p.0[0])));
    if mean < DARK {
        return Some("太暗");
    }
    if mean > BRIGHT {
        return Some("太亮");
    }
    if contrast < FLAT {
        return Some("看不到內容，可能被擋住");
    }
    let at = |x: u32, y: u32| f64::from(small.get_pixel(x, y).0[0]);
    let inside = (1..high - 1).flat_map(|y| (1..WIDE - 1).map(move |x| (x, y)));
    let edges = inside.map(|(x, y)| at(x - 1, y) + at(x + 1, y) + at(x, y - 1) + at(x, y + 1) - 4.0 * at(x, y));
    let (_, detail) = spread(edges);
    (detail / contrast < SOFT).then_some("太模糊")
}

#[cfg(test)]
mod tests {
    use super::judge;
    use image::{DynamicImage, GrayImage, Luma};

    /// 大小不一的格子，像有輪廓的場景。
    fn scene(light: impl Fn(u8) -> u8) -> DynamicImage {
        DynamicImage::ImageLuma8(GrayImage::from_fn(640, 360, |x, y| {
            Luma([light(((x / 37 * 71 + y / 29 * 113) % 200) as u8 + 20)])
        }))
    }

    #[test]
    fn unclear_pictures_are_named() {
        assert_eq!(judge(&scene(|v| v)), None);
        assert_eq!(judge(&scene(|v| v / 16)), Some("太暗"));
        assert_eq!(judge(&scene(|v| 245 + v / 32)), Some("太亮"));
        assert_eq!(judge(&scene(|v| 100 + v / 64)), Some("看不到內容，可能被擋住"));
        assert_eq!(judge(&scene(|v| v).blur(12.0)), Some("太模糊"));
        assert_eq!(judge(&scene(|v| v).blur(1.0)), None, "一點點模糊還看得清楚");
    }
}
