use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// 給前端的錯誤：前端看 code 分辨，message 給人看。
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
        }
    }

    pub fn internal() -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", "伺服器出錯，請稍後再試")
    }

    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_input", message)
    }

    /// 沒權限看的東西也說找不到，不透露它存在。
    pub fn missing(what: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, "missing", format!("找不到{what}"))
    }

    pub fn not_allowed() -> Self {
        Self::new(StatusCode::FORBIDDEN, "not_allowed", "你的權限不能做這件事")
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({"code": self.code, "message": self.message}))).into_response()
    }
}

impl From<store::Error> for ApiError {
    fn from(error: store::Error) -> Self {
        use store::Error as E;
        let (status, code) = match &error {
            E::NoEvent | E::NoImage | E::NoDoc(_) | E::NoUser | E::NoFile => (StatusCode::NOT_FOUND, "missing"),
            E::Changed => (StatusCode::CONFLICT, "changed"),
            E::NameTaken(..) => (StatusCode::CONFLICT, "name_taken"),
            E::Unfit(_) | E::LastAdmin => (StatusCode::BAD_REQUEST, "bad_input"),
            E::Database(_) | E::File(_) | E::Json(_) | E::Random(_) | E::Version { .. } => {
                (StatusCode::INTERNAL_SERVER_ERROR, "storage")
            }
        };
        Self::new(status, code, error.to_string())
    }
}

impl From<report::Error> for ApiError {
    fn from(error: report::Error) -> Self {
        match error {
            report::Error::Store(inner) => inner.into(),
            report::Error::Csv(_) | report::Error::Zip(_) | report::Error::Io(_) => {
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, "export", error.to_string())
            }
        }
    }
}

impl From<brain::Error> for ApiError {
    fn from(error: brain::Error) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, "model", error.to_string())
    }
}

impl From<assist::Error> for ApiError {
    fn from(error: assist::Error) -> Self {
        match error {
            assist::Error::Store(inner) => inner.into(),
            assist::Error::Brain(inner) => inner.into(),
        }
    }
}

impl From<media::Error> for ApiError {
    fn from(error: media::Error) -> Self {
        Self::new(StatusCode::BAD_GATEWAY, "media", error.to_string())
    }
}

impl From<detect::Error> for ApiError {
    fn from(error: detect::Error) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "detect", error.to_string())
    }
}

impl From<dataset::Error> for ApiError {
    fn from(error: dataset::Error) -> Self {
        use dataset::Error as E;
        match error {
            E::Store(inner) => inner.into(),
            E::Detect(inner) => inner.into(),
            E::Empty | E::Busy => Self::bad(error.to_string()),
            E::File(_) | E::Zip(_) | E::Json(_) => {
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, "storage", error.to_string())
            }
        }
    }
}

impl From<std::io::Error> for ApiError {
    fn from(error: std::io::Error) -> Self {
        store::Error::from(error).into()
    }
}

impl From<serde_json::Error> for ApiError {
    fn from(error: serde_json::Error) -> Self {
        Self::bad(format!("內容不對：{error}"))
    }
}

impl From<QueryRejection> for ApiError {
    fn from(error: QueryRejection) -> Self {
        Self::bad(format!("查詢條件不對：{}", error.body_text()))
    }
}

impl From<JsonRejection> for ApiError {
    fn from(error: JsonRejection) -> Self {
        Self::new(
            error.status(),
            "bad_input",
            format!("送出的內容不對：{}", error.body_text()),
        )
    }
}
