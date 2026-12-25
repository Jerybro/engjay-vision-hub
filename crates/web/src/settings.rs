//! 啟動設定。不安全的組合在這裡就建不起來，所以拿得到 Settings 就代表可以放心啟動。

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use chrono_tz::Tz;

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum SettingsError {
    #[error("要讓其他電腦連進來，必須先設 HUB_PASSWORD（至少 8 個字）")]
    NeedPassword,
    #[error("HUB_VLM_URL 和 HUB_VLM_MODEL 要一起設")]
    HalfVlm,
    #[error("{0} 的值「{1}」不對")]
    Bad(&'static str, String),
}

#[derive(Clone)]
pub struct VlmSettings {
    pub url: String,
    pub model: String,
    pub key: String,
}

#[derive(Clone)]
pub struct Settings {
    data: PathBuf,
    address: SocketAddr,
    password: String,
    zone: Tz,
    vlm: Option<VlmSettings>,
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
        if !host.is_loopback() && password.chars().count() < 8 {
            return Err(SettingsError::NeedPassword);
        }
        let vlm = match (get("HUB_VLM_URL"), get("HUB_VLM_MODEL")) {
            (Some(url), Some(model)) => Some(VlmSettings {
                url,
                model,
                key: text("HUB_VLM_KEY"),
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
            vlm,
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

    pub(crate) fn vlm(&self) -> Option<&VlmSettings> {
        self.vlm.as_ref()
    }

    /// 沒設密碼：只服務這台電腦自己。
    pub(crate) fn local_only(&self) -> bool {
        self.password.is_empty()
    }
}
