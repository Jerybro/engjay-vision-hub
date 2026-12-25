//! 用 ONNX 模型找出畫面裡的東西。模型檔由使用者提供；有 NVIDIA 顯示卡就用顯示卡。

mod output;
pub mod quality;

use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};

use image::imageops::FilterType;
use image::{DynamicImage, RgbImage};
use ort::ep;
use ort::session::Session;
use ort::value::{Tensor, ValueType};
use rules::Found;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("找不到 ONNX Runtime（{0}）；請設定 HUB_ONNXRUNTIME 指到它的檔案")]
    NoRuntime(String),
    #[error("還沒設定 HUB_ONNXRUNTIME，不能偵測物件")]
    NotSet,
    #[error("模型不能用：{0}")]
    Model(String),
    #[error("畫面讀不出來：{0}")]
    Picture(#[from] image::ImageError),
}

impl From<ort::Error> for Error {
    fn from(error: ort::Error) -> Self {
        Self::Model(error.to_string())
    }
}

/// 沒載入就用會讓整個程式停掉，所以記下來先檢查
static LOADED: OnceLock<()> = OnceLock::new();

/// 整個程式只要做一次。
pub fn load_runtime(library: &Path) -> Result<(), Error> {
    let ready = ort::init_from(library).map_err(|e| Error::NoRuntime(e.to_string()))?;
    ready.commit();
    LOADED.get_or_init(|| ());
    Ok(())
}

pub struct Detector {
    session: Mutex<Session>,
    input: String,
    size: (u32, u32),
    classes: Vec<String>,
    /// 用顯示卡還是處理器，給人看的
    pub device: &'static str,
}

impl Detector {
    pub fn open(file: &Path, classes: &[String]) -> Result<Self, Error> {
        LOADED.get().ok_or(Error::NotSet)?;
        let (session, device) = match open_with(file, true) {
            Ok(session) => (session, "NVIDIA 顯示卡"),
            Err(_no_cuda) => (open_with(file, false)?, "處理器"),
        };
        let input = session
            .inputs()
            .first()
            .ok_or_else(|| Error::Model("沒有輸入".into()))?;
        let ValueType::Tensor { shape, .. } = input.dtype() else {
            return Err(Error::Model("輸入不是影像".into()));
        };
        let side = |i: usize| shape.get(i).map_or(640, |n| if *n > 0 { *n as u32 } else { 640 });
        if shape.len() != 4 || shape.get(1).is_some_and(|c| *c != 3 && *c > 0) {
            return Err(Error::Model("輸入要是 [1, 3, 高, 寬]".into()));
        }
        let (name, size) = (input.name().to_owned(), (side(3), side(2)));
        if size.0 > 4096 || size.1 > 4096 {
            return Err(Error::Model("輸入尺寸太大".into()));
        }
        let detector = Self {
            session: Mutex::new(session),
            input: name,
            size,
            classes: classes.to_vec(),
            device,
        };
        detector.find(&DynamicImage::ImageRgb8(RgbImage::new(64, 64)), 0.5)?; // 先跑一次，輸出看不懂現在就知道
        Ok(detector)
    }

    pub fn classes(&self) -> &[String] {
        &self.classes
    }

    /// 回傳信心至少 least 的，重疊的只留最有把握的。
    pub fn find(&self, picture: &DynamicImage, least: f32) -> Result<Vec<Found>, Error> {
        let (wide, high) = self.size;
        let scale = (f64::from(wide) / f64::from(picture.width())).min(f64::from(high) / f64::from(picture.height()));
        let fit = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
        let (w, h) = (fit(picture.width()).min(wide), fit(picture.height()).min(high));
        let small = image::imageops::resize(&picture.to_rgb8(), w, h, FilterType::Triangle);
        let (left, top) = ((wide - w) / 2, (high - h) / 2);
        let plane = (wide * high) as usize;
        let mut input = vec![114.0 / 255.0; plane * 3];
        for (x, y, pixel) in small.enumerate_pixels() {
            let at = ((y + top) * wide + x + left) as usize;
            for (channel, value) in pixel.0.iter().enumerate() {
                if let Some(slot) = input.get_mut(plane * channel + at) {
                    *slot = f32::from(*value) / 255.0;
                }
            }
        }
        let tensor = Tensor::from_array(([1usize, 3, high as usize, wide as usize], input))?;
        let mut session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        let outputs = session.run(ort::inputs![self.input.as_str() => tensor])?;
        let (_, first) = outputs.iter().next().ok_or_else(|| Error::Model("沒有輸出".into()))?;
        let (shape, data) = first.try_extract_tensor::<f32>()?;
        let raw = output::read(shape, data, self.classes.len(), least).map_err(Error::Model)?;
        let place = output::Place {
            left: f64::from(left),
            top: f64::from(top),
            width: f64::from(w),
            height: f64::from(h),
        };
        Ok(output::settle(raw, &place, &self.classes))
    }
}

fn open_with(file: &Path, cuda: bool) -> Result<Session, Error> {
    let wrong = |e: ort::Error<ort::session::builder::SessionBuilder>| Error::Model(e.to_string());
    let builder = Session::builder()?;
    let mut builder = if cuda {
        builder
            .with_execution_providers([ep::CUDA::default().build().error_on_failure()])
            .map_err(wrong)?
    } else {
        builder
    };
    Ok(builder.commit_from_file(file)?)
}
