use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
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
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        if self.code == "login_page" {
            return Redirect::to("/login").into_response();
        }
        (self.status, Json(json!({"code": self.code, "message": self.message}))).into_response()
    }
}

impl From<store::Error> for ApiError {
    fn from(error: store::Error) -> Self {
        use store::Error as E;
        let (status, code) = match &error {
            E::NoEvent => (StatusCode::NOT_FOUND, "no_event"),
            E::NoImage => (StatusCode::NOT_FOUND, "no_image"),
            E::Changed => (StatusCode::CONFLICT, "changed"),
            E::DeviceExists(_) => (StatusCode::CONFLICT, "device_exists"),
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
            report::Error::Csv(_) => Self::new(StatusCode::INTERNAL_SERVER_ERROR, "csv", error.to_string()),
        }
    }
}

impl From<QueryRejection> for ApiError {
    fn from(error: QueryRejection) -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "bad_input",
            format!("查詢條件不對：{}", error.body_text()),
        )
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
