//! 頭部馬賽克：用人形框的上緣估頭的位置。不是人臉辨識，所以側臉、背面也遮得到；但人沒被偵測到就遮不到。

use image::imageops::FilterType;
use image::{DynamicImage, GenericImage, GenericImageView};
use model::Area;

/// 頭大約佔站著的人的上面四分之一；多遮一點
const HEAD: f64 = 0.28;

pub fn heads(picture: &mut DynamicImage, people: &[Area]) -> Result<(), image::ImageError> {
    let (wide, high) = (f64::from(picture.width()), f64::from(picture.height()));
    for a in people {
        let (x, y) = ((a.x * wide) as u32, (a.y * high) as u32);
        let w = ((a.w * wide).ceil() as u32).min(picture.width().saturating_sub(x));
        let h = ((a.h * HEAD * high).ceil() as u32).min(picture.height().saturating_sub(y));
        if w == 0 || h == 0 {
            continue;
        }
        let part = picture.view(x, y, w, h).to_image();
        let coarse = image::imageops::resize(&part, 4.min(w), 4.min(h), FilterType::Triangle);
        picture.copy_from(&image::imageops::resize(&coarse, w, h, FilterType::Nearest), x, y)?;
    }
    Ok(())
}

pub fn jpeg(picture: &DynamicImage) -> Result<Vec<u8>, image::ImageError> {
    let mut data = std::io::Cursor::new(Vec::new());
    picture
        .to_rgb8()
        .write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut data, 88))?;
    Ok(data.into_inner())
}

#[cfg(test)]
mod tests {
    use image::{DynamicImage, Rgb, RgbImage};
    use model::Area;

    #[test]
    fn heads_are_flattened_and_the_rest_is_untouched() {
        let checker = RgbImage::from_fn(
            200,
            200,
            |x, y| if (x + y) % 2 == 0 { Rgb([255; 3]) } else { Rgb([0; 3]) },
        );
        let mut picture = DynamicImage::ImageRgb8(checker.clone());
        super::heads(
            &mut picture,
            &[
                Area {
                    x: 0.2,
                    y: 0.2,
                    w: 0.3,
                    h: 0.8,
                },
                Area {
                    x: 0.9,
                    y: 0.9,
                    w: 0.5,
                    h: 0.5,
                },
            ],
        )
        .unwrap();
        let done = picture.to_rgb8();
        let inside = |x, y| done.get_pixel(x, y).0[0].abs_diff(128);
        assert!(inside(50, 50) < 20 && inside(51, 50) < 20, "看不出原來的花紋");
        assert_eq!(done.get_pixel(50, 150), checker.get_pixel(50, 150));
    }
}
