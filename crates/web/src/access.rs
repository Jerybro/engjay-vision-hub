//! 是誰在用、能不能用。裝置上報走自己的接收碼。

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use argon2::Argon2;
use axum::http::{HeaderMap, Method, StatusCode, header};
use model::{Role, User};
use store::Store;

use crate::error::ApiError;
use crate::gate::Gate;
use crate::now;

const COOKIE: &str = "hub_session";
const KEEP: i64 = 12 * 3600;
const TRIES: usize = 10;
/// 沒有這個帳號時拿來比對的假密碼；格式要和真的一樣，花的時間才會一樣
const NOBODY: &str = concat!(
    "00000000000000000000000000000000$",
    "0000000000000000000000000000000000000000000000000000000000000000"
);
const MINUTE: Duration = Duration::from_secs(60);

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn stretch(password: &str, salt: &str) -> Result<String, ApiError> {
    let mut out = [0u8; 32];
    // 只有參數不對才會失敗，這裡的參數是固定的
    Argon2::default()
        .hash_password_into(password.as_bytes(), salt.as_bytes(), &mut out)
        .map_err(|_bad_setup| ApiError::internal())?;
    Ok(hex(&out))
}

pub fn hash_password(password: &str) -> Result<String, ApiError> {
    if !(8..=200).contains(&password.chars().count()) {
        return Err(ApiError::bad("密碼至少 8 個字"));
    }
    let mut salt = [0u8; 16];
    getrandom::fill(&mut salt).map_err(store::Error::Random)?;
    let salt = hex(&salt);
    Ok(format!("{salt}${}", stretch(password, &salt)?))
}

fn matches(password: &str, stored: &str) -> Result<bool, ApiError> {
    let Some((salt, hash)) = stored.split_once('$') else {
        return Ok(false);
    };
    let tried = stretch(password, salt)?;
    // 每個字都比完才回答，花的時間不會透露對了幾個字
    Ok(tried.len() == hash.len() && tried.bytes().zip(hash.bytes()).fold(0, |bad, (a, b)| bad | (a ^ b)) == 0)
}

/// 還沒有任何帳號、又只開給這台電腦時，不用登入。
pub fn this_computer() -> User {
    User {
        id: 0,
        name: "本機使用者".into(),
        role: Role::Admin,
        sites: Vec::new(),
        active: true,
        last_seen: None,
    }
}

#[derive(Default)]
pub struct Access {
    failures: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl Access {
    /// 同一個帳號一分鐘最多錯 10 次。
    fn slow_down(&self, name: &str, failed: bool) -> Result<(), ApiError> {
        let mut all = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, times| times.back().is_some_and(|t| t.elapsed() < MINUTE));
        let times = all.entry(name.to_owned()).or_default();
        times.retain(|t| t.elapsed() < MINUTE);
        if times.len() >= TRIES {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "too_many",
                "試太多次了，請一分鐘後再試",
            ));
        }
        if failed {
            times.push_back(Instant::now());
        }
        Ok(())
    }

    /// 帳號密碼都對，就回傳要設的 cookie。
    pub fn login(&self, store: &Store, name: &str, password: &str) -> Result<String, ApiError> {
        self.slow_down(name, false)?;
        let found = store.user_password(name)?;
        // 沒有這個帳號也花一樣的時間算，外面分不出來
        let stored = found.as_ref().map_or(NOBODY, |(_, p)| p.as_str());
        let right = matches(password, stored)?;
        let Some((user, _)) = found.filter(|_| right) else {
            self.slow_down(name, true)?;
            return Err(ApiError::new(
                StatusCode::UNAUTHORIZED,
                "wrong_password",
                "帳號或密碼不對",
            ));
        };
        let token = store.open_session(user.id, now() + KEEP, now())?;
        store.note(&user.name, "登入", "", now())?;
        Ok(format!(
            "{COOKIE}={token}; Max-Age={KEEP}; Path=/; HttpOnly; SameSite=Strict"
        ))
    }

    /// 再確認一次自己的密碼。
    pub fn confirm(&self, store: &Store, user: &User, password: &str) -> Result<(), ApiError> {
        self.slow_down(&user.name, false)?;
        let stored = store.user_password(&user.name)?.map(|(_, p)| p).unwrap_or_default();
        if matches(password, &stored)? {
            return Ok(());
        }
        self.slow_down(&user.name, true)?;
        Err(ApiError::bad("目前的密碼不對"))
    }
}

pub fn session(headers: &HeaderMap) -> Option<String> {
    let cookies = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'));
    cookies
        .filter_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))
        .next()
        .map(str::to_owned)
}

/// 認出是誰。認不出來是 None；不該收的請求是錯誤。
pub async fn identify(
    gate: &Gate,
    method: &Method,
    headers: &HeaderMap,
    loopback: bool,
) -> Result<Option<User>, ApiError> {
    let text = |name| {
        headers
            .get(name)
            .and_then(|v: &axum::http::HeaderValue| v.to_str().ok())
            .unwrap_or_default()
            .to_owned()
    };
    let host = text(header::HOST);
    let origin = headers.get(header::ORIGIN).map(|v| v.to_str().unwrap_or("?"));
    let changes = !matches!(*method, Method::GET | Method::HEAD);
    if changes && origin.is_some_and(|o| o.split_once("://").is_none_or(|(_, from)| from != host)) {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "cross_site",
            "不接受其他網站送來的操作",
        ));
    }
    if let Some(key) = text(header::AUTHORIZATION).strip_prefix("Bearer ") {
        let key = key.trim().to_owned();
        return gate.run(move |s| s.key_user(&key, now())).await;
    }
    let token = session(headers);
    let (known, empty) = gate
        .run(move |s| {
            let known = token.map_or(Ok(None), |t| s.session_user(&t, now()))?;
            Ok::<_, store::Error>((known, s.users()?.is_empty()))
        })
        .await?;
    if known.is_some() || !empty || !loopback {
        return Ok(known);
    }
    if !is_local(&host) {
        // 擋掉外部網站把自己的網域指到 127.0.0.1 來偷看
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "local_only",
            "還沒有帳號時，只能用 http://localhost 開啟",
        ));
    }
    Ok(Some(this_computer()))
}

fn is_local(host: &str) -> bool {
    let name = host
        .rsplit_once(':')
        .filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()))
        .map_or(host, |(n, _)| n);
    ["localhost", "127.0.0.1", "[::1]"].contains(&name)
}
