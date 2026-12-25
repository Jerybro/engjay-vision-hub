//! 設定類的資料：地點、攝影機、任務、通知、工單、資料集、模型。數量不多，整份存、整份讀。
//!
//! 加一種：寫一個型別、實作 `Doc`、在 `DocKind` 加一筆。存取、版本檢查、API 都不用另外寫。

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::task::check_schedule;
use crate::{Role, Schedule, Severity, Task, sized, within};

choices! {
    DocKind {
        Site = "sites", "地點";
        Camera = "cameras", "攝影機";
        Task = "tasks", "AI 任務";
        Channel = "channels", "通知";
        Order = "orders", "工單";
        Dataset = "datasets", "資料集";
        Model = "models", "模型";
        Clip = "clips", "影片片段";
    }
}

impl DocKind {
    /// 誰可以改。看得到的人都可以讀，除了通知（裡面有對外的位址）。
    pub const fn writer(self) -> Role {
        match self {
            Self::Site | Self::Channel | Self::Model => Role::Admin,
            Self::Camera | Self::Task | Self::Dataset => Role::Manager,
            Self::Order | Self::Clip => Role::Operator,
        }
    }

    pub const fn reader(self) -> Role {
        match self {
            Self::Channel => Role::Admin,
            _ => Role::Viewer,
        }
    }
}

pub trait Doc: Serialize + DeserializeOwned + Clone + Send + 'static {
    const KIND: DocKind;
    fn check(&self) -> Result<(), String>;
    /// 不可以重複的名稱；空白代表不檢查
    fn name(&self) -> &str;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub name: String,
    #[serde(default)]
    pub note: String,
    /// 平面圖的檔名（存在資料夾裡）
    #[serde(default)]
    pub plan: Option<String>,
}

impl Doc for Site {
    const KIND: DocKind = DocKind::Site;
    fn check(&self) -> Result<(), String> {
        sized("備註", &self.note, 0, 500)?;
        sized("名稱", &self.name, 1, 40)
    }
    fn name(&self) -> &str {
        &self.name
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Camera {
    pub name: String,
    pub site: i64,
    /// rtsp、http(s)、video:檔名、demo:編號；空的代表只收裝置警報，不接影像
    #[serde(default)]
    pub url: String,
    pub active: bool,
    /// 每秒幾張，給即時畫面與偵測用
    #[serde(default = "five")]
    pub fps: u32,
    #[serde(default)]
    pub record: bool,
    #[serde(default = "week")]
    pub keep_days: u32,
    /// 每幾秒請看圖模型描述一次畫面，之後可以用文字找；0 不做
    #[serde(default)]
    pub describe: u32,
    /// 對應到哪台裝置的哪個通道
    #[serde(default)]
    pub device: Option<i64>,
    #[serde(default)]
    pub channel: String,
    /// 在平面圖上的位置，0–1
    #[serde(default)]
    pub spot: Option<crate::Point>,
}

const fn five() -> u32 {
    5
}

const fn week() -> u32 {
    7
}

/// 影像來源只收這幾種，其他協定（例如讀本機檔案）一律不給 ffmpeg。
pub const SOURCES: [&str; 6] = ["rtsp://", "rtsps://", "http://", "https://", "video:", "demo:"];

impl Doc for Camera {
    const KIND: DocKind = DocKind::Camera;
    fn check(&self) -> Result<(), String> {
        sized("名稱", &self.name, 1, 40)?;
        sized("影像位址", &self.url, 0, 500)?;
        within("每秒張數", self.fps, 1, 15)?;
        within("錄影保留天數", self.keep_days, 1, 365)?;
        within("描述間隔", self.describe, 0, 86_400)?;
        if self.describe > 0 && self.describe < 5 {
            return Err("描述間隔至少 5 秒".into());
        }
        if !self.url.is_empty() && !SOURCES.iter().any(|s| self.url.starts_with(s)) {
            return Err("影像位址要用 rtsp:// 或 http:// 開頭".into());
        }
        if self.url.chars().any(char::is_control) {
            return Err("影像位址有看不見的字元".into());
        }
        Ok(())
    }
    fn name(&self) -> &str {
        &self.name
    }
}

/// 位址裡的帳號密碼換成星號；給畫面看的一律用這個。
pub fn hide_password(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url.to_owned();
    };
    let end = rest.find('/').unwrap_or(rest.len());
    match rest.get(..end).and_then(|host| host.rfind('@')) {
        Some(at) => format!("{scheme}://***{}", rest.get(at..).unwrap_or_default()),
        None => url.to_owned(),
    }
}

impl Doc for Task {
    const KIND: DocKind = DocKind::Task;
    fn check(&self) -> Result<(), String> {
        Self::check(self)
    }
    fn name(&self) -> &str {
        &self.name
    }
}

/// 送到哪裡。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Net {
    /// 整筆警報的 JSON
    Webhook { url: String },
    /// Teams、Slack、Google Chat 都收的 {"text": …}
    Chat { url: String },
    /// LINE 官方帳號
    Line { token: String, to: String },
    Email {
        host: String,
        port: u16,
        user: String,
        password: String,
        from: String,
        to: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    pub severity: Severity,
    /// 空的代表全部
    #[serde(default)]
    pub sites: Vec<i64>,
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub schedule: Schedule,
    /// 等 AI 複核完，AI 不同意的就不送
    #[serde(default)]
    pub after_ai: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Channel {
    pub name: String,
    pub active: bool,
    pub net: Net,
    pub route: Route,
    /// 同一台攝影機、同一種警報，幾秒內只送一次
    pub quiet: u32,
}

impl Doc for Channel {
    const KIND: DocKind = DocKind::Channel;
    fn check(&self) -> Result<(), String> {
        sized("名稱", &self.name, 1, 40)?;
        within("安靜秒數", self.quiet, 0, 86_400)?;
        check_schedule(&self.route.schedule)?;
        let web = |url: &str| url.starts_with("https://") || url.starts_with("http://");
        match &self.net {
            Net::Webhook { url } | Net::Chat { url } if !web(url) => Err("網址要用 https:// 或 http:// 開頭".into()),
            Net::Webhook { .. } | Net::Chat { .. } => Ok(()),
            Net::Line { token, to } => {
                sized("LINE 權杖", token, 1, 500).and_then(|()| sized("LINE 收件對象", to, 1, 100))
            }
            Net::Email { host, from, to, .. } => {
                sized("郵件主機", host, 1, 200)?;
                if from.contains('@') && !to.is_empty() && to.iter().all(|t| t.contains('@')) {
                    Ok(())
                } else {
                    Err("寄件人和收件人要是電子郵件位址".into())
                }
            }
        }
    }
    fn name(&self) -> &str {
        &self.name
    }
}

choices! {
    OrderState {
        Todo = "todo", "待處理";
        Doing = "doing", "處理中";
        Done = "done", "已完成";
        Checked = "checked", "已確認";
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OrderNote {
    pub at: i64,
    pub who: String,
    pub text: String,
}

/// 工單：把警報交給某個人去改善，追到確認為止。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    pub title: String,
    #[serde(default)]
    pub event: Option<i64>,
    #[serde(default)]
    pub site: Option<i64>,
    pub owner: String,
    /// YYYY-MM-DD
    #[serde(default)]
    pub due: Option<String>,
    pub state: OrderState,
    #[serde(default)]
    pub notes: Vec<OrderNote>,
}

impl Doc for Order {
    const KIND: DocKind = DocKind::Order;
    fn check(&self) -> Result<(), String> {
        sized("負責人", &self.owner, 1, 40)?;
        within("留言數", self.notes.len(), 0, 500)?;
        self.notes.iter().try_for_each(|n| sized("留言", &n.text, 1, 1000))?;
        let date = |d: &str| {
            d.len() == 10
                && d.bytes().enumerate().all(|(i, b)| {
                    if i == 4 || i == 7 {
                        b == b'-'
                    } else {
                        b.is_ascii_digit()
                    }
                })
        };
        if self.due.as_deref().is_some_and(|d| !date(d)) {
            return Err("期限要是日期".into());
        }
        sized("標題", &self.title, 1, 100)
    }
    fn name(&self) -> &str {
        ""
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dataset {
    pub name: String,
    pub classes: Vec<String>,
}

fn check_classes(classes: &[String]) -> Result<(), String> {
    within("類別數", classes.len(), 1, 1000)?;
    for (i, class) in classes.iter().enumerate() {
        sized("類別名稱", class, 1, 60)?;
        if classes.iter().skip(i + 1).any(|c| c == class) {
            return Err(format!("類別「{class}」重複了"));
        }
    }
    Ok(())
}

impl Doc for Dataset {
    const KIND: DocKind = DocKind::Dataset;
    fn check(&self) -> Result<(), String> {
        sized("名稱", &self.name, 1, 40)?;
        check_classes(&self.classes)
    }
    fn name(&self) -> &str {
        &self.name
    }
}

/// 一個可以拿來偵測的模型版本。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trained {
    pub name: String,
    #[serde(default)]
    pub note: String,
    /// 資料夾裡的檔名
    pub file: String,
    pub classes: Vec<String>,
    /// 目前拿來偵測的那一個
    #[serde(default)]
    pub active: bool,
    /// 在哪個資料集上量過、結果如何
    #[serde(default)]
    pub score: Option<serde_json::Value>,
}

impl Doc for Trained {
    const KIND: DocKind = DocKind::Model;
    fn check(&self) -> Result<(), String> {
        sized("名稱", &self.name, 1, 60)?;
        sized("說明", &self.note, 0, 500)?;
        check_classes(&self.classes)
    }
    fn name(&self) -> &str {
        &self.name
    }
}

/// 從錄影剪出來、另外保留的一段；不會被自動清掉。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clip {
    pub name: String,
    pub camera: i64,
    pub start: i64,
    pub end: i64,
    pub file: String,
    pub who: String,
}

impl Doc for Clip {
    const KIND: DocKind = DocKind::Clip;
    fn check(&self) -> Result<(), String> {
        sized("名稱", &self.name, 1, 80)?;
        within("片段長度（秒）", self.end - self.start, 1, 3600)
    }
    fn name(&self) -> &str {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::hide_password;

    #[test]
    fn passwords_never_reach_the_screen() {
        assert_eq!(
            hide_password("rtsp://a:p@ss@10.0.0.1:554/s?x=@1"),
            "rtsp://***@10.0.0.1:554/s?x=@1"
        );
        assert_eq!(hide_password("rtsp://10.0.0.1/s"), "rtsp://10.0.0.1/s");
        assert_eq!(hide_password("video:abc"), "video:abc");
    }
}
