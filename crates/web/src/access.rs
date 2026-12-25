//! 登入與跨站防護。裝置上報走自己的接收碼。

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::Request;
use axum::http::{HeaderMap, Method, StatusCode, header};
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::error::ApiError;

const COOKIE: &str = "hub_session";
const KEEP: u64 = 12 * 3600;
const TRIES: usize = 10;
const MINUTE: Duration = Duration::from_secs(60);

pub struct Access {
    password: String,
    /// 每次啟動重新產生，所以重開就要重新登入
    secret: [u8; 32],
    failures: Mutex<VecDeque<Instant>>,
}

impl Access {
    pub fn new(password: &str) -> store::Result<Self> {
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).map_err(store::Error::Random)?;
        Ok(Self {
            password: password.into(),
            secret,
            failures: Mutex::default(),
        })
    }

    #[expect(clippy::expect_used, reason = "HMAC 接受任何長度的金鑰，不會失敗")]
    fn mac(&self, text: &str) -> Hmac<Sha256> {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.secret).expect("任何長度都可以");
        mac.update(text.as_bytes());
        mac
    }

    /// 密碼對就回傳要設的 cookie。一分鐘最多錯 10 次。
    pub fn login(&self, password: &str) -> Result<String, ApiError> {
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        failures.retain(|at| at.elapsed() < MINUTE);
        if failures.len() >= TRIES {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many",
                "試太多次了，請一分鐘後再試",
            ));
        }
        // 比兩邊的雜湊，花的時間不會透露密碼對了幾個字
        if self
            .mac(password)
            .verify_slice(&self.mac(&self.password).finalize().into_bytes())
            .is_err()
        {
            failures.push_back(Instant::now());
            return Err(ApiError::new(StatusCode::UNAUTHORIZED, "wrong_password", "密碼不對"));
        }
        let until = (now() + KEEP).to_string();
        let sign: String = self
            .mac(&until)
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Ok(format!(
            "{COOKIE}={until}.{sign}; Max-Age={KEEP}; Path=/; HttpOnly; SameSite=Strict"
        ))
    }

    fn logged_in(&self, headers: &HeaderMap) -> bool {
        let cookies = headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'));
        cookies
            .filter_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('=')?.split_once('.'))
            .any(|(until, sign)| {
                let bytes: Option<Vec<u8>> = (0..sign.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(sign.get(i..i + 2)?, 16).ok())
                    .collect();
                let genuine = bytes.is_some_and(|b| self.mac(until).verify_slice(&b).is_ok());
                genuine && until.parse::<u64>().is_ok_and(|until| until > now())
            })
    }

    pub fn check(&self, request: &Request, local_only: bool) -> Result<(), ApiError> {
        let (path, headers) = (request.uri().path(), request.headers());
        let host = headers
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        if local_only && !is_local(host) {
            // 擋掉外部網站把自己的網域指到 127.0.0.1 來偷看
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "local_only",
                "沒設密碼時只能用 http://localhost 開啟",
            ));
        }
        if path.starts_with("/ingest/") {
            return Ok(());
        }
        let origin = headers.get(header::ORIGIN).map(|v| v.to_str().unwrap_or("?"));
        let changes = !matches!(*request.method(), Method::GET | Method::HEAD);
        if changes && origin.is_some_and(|o| o.split_once("://").is_none_or(|(_, from)| from != host)) {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "cross_site",
                "不接受其他網站送來的操作",
            ));
        }
        let open = local_only || path == "/login" || path.starts_with("/static/") || self.logged_in(headers);
        match (open, path) {
            (true, _) => Ok(()),
            (false, "/") => Err(ApiError::new(StatusCode::SEE_OTHER, "login_page", "")),
            (false, _) => Err(ApiError::new(StatusCode::UNAUTHORIZED, "need_login", "請先登入")),
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn is_local(host: &str) -> bool {
    let name = host
        .rsplit_once(':')
        .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()))
        .map_or(host, |(n, _)| n);
    ["localhost", "127.0.0.1", "[::1]"].contains(&name)
}
