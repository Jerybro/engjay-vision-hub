//! 啟動設定。不安全的組合在這裡就建不起來，所以拿得到 Settings 就代表可以放心啟動。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use chrono_tz::Tz;

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum SettingsError {
    #[error("HUB_VLM_URL 和 HUB_VLM_MODEL 要一起設")]
    HalfVlm,
    #[error("{0} 的值「{1}」不對")]
    Bad(&'static str, String),
}

#[derive(Clone)]
pub struct Settings {
    data: PathBuf,
    address: SocketAddr,
    password: String,
    zone: Tz,
    brain: Option<brain::Settings>,
    ffmpeg: PathBuf,
    onnx_runtime: Option<PathBuf>,
    trainer: Vec<String>,
    public_url: String,
}

impl Settings {
    /// find 給名稱、回環境變數的值；空白當作沒設。
    pub fn read(find: impl Fn(&str) -> Option<String>) -> Result<Self, SettingsError> {
        let get = |name: &str| find(name).map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let text = |name: &str| get(name).unwrap_or_default();
        let bad = |name: &'static str| move |value: String| SettingsError::Bad(name, value);

        let host: IpAddr = get("HUB_HOST").map_or(Ok(Ipv4Addr::LOCALHOST.into()), |v| {
            v.parse().map_err(|_unreadable| bad("HUB_HOST")(v))
        })?;
        let port: u16 = get("HUB_PORT").map_or(Ok(8720), |v| v.parse().map_err(|_unreadable| bad("HUB_PORT")(v)))?;
        let zone: Tz = get("HUB_TIMEZONE").map_or(Ok(chrono_tz::Asia::Taipei), |v| {
            v.parse().map_err(|_unreadable| bad("HUB_TIMEZONE")(v))
        })?;
        let password = text("HUB_PASSWORD");
        let brain = match (get("HUB_VLM_URL"), get("HUB_VLM_MODEL")) {
            (Some(url), Some(model)) => Some(brain::Settings {
                url,
                model,
                key: text("HUB_VLM_KEY"),
                embed_model: get("HUB_EMBED_MODEL"),
            }),
            (None, None) => None,
            _ => return Err(SettingsError::HalfVlm),
        };
        let data = get("HUB_DATA").map_or_else(|| "data".into(), PathBuf::from);
        Ok(Self {
            data,
            address: (host, port).into(),
            password,
            zone,
            brain,
            ffmpeg: get("HUB_FFMPEG").map_or_else(|| "ffmpeg".into(), PathBuf::from),
            onnx_runtime: get("HUB_ONNXRUNTIME").map(PathBuf::from),
            trainer: text("HUB_TRAINER").split_whitespace().map(str::to_owned).collect(),
            public_url: text("HUB_PUBLIC_URL"),
        })
    }

    /// 同樣的設定，換一個資料夾；示範模式用。
    pub fn with_data(self, data: PathBuf) -> Self {
        Self { data, ..self }
    }

    pub fn data(&self) -> &PathBuf {
        &self.data
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn zone(&self) -> Tz {
        self.zone
    }

    pub(crate) fn password(&self) -> &str {
        &self.password
    }

    pub(crate) fn brain(&self) -> Option<&brain::Settings> {
        self.brain.as_ref()
    }

    pub fn ffmpeg(&self) -> &PathBuf {
        &self.ffmpeg
    }

    /// ONNX Runtime 的檔案；沒設就不能偵測物件。
    pub fn onnx_runtime(&self) -> Option<&PathBuf> {
        self.onnx_runtime.as_ref()
    }

    pub(crate) fn trainer(&self) -> &[String] {
        &self.trainer
    }

    pub(crate) fn public_url(&self) -> &str {
        &self.public_url
    }

    /// 只開給這台電腦自己。
    pub(crate) fn loopback(&self) -> bool {
        self.address.ip().is_loopback()
    }
}
