//! 網頁與 API。只負責把下面各層接起來。

mod access;
mod api;
mod error;
mod gate;
mod pages;
mod settings;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::extract::{Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Redirect, Response};
use brain::Brain;
use dataset::Trainer;
use engine::{Engine, Options};
use model::{Role, User};
use store::Store;
use tokio::sync::Semaphore;
use verify::Worker;

use access::Access;
use error::ApiError;
use gate::Gate;
pub use settings::{Settings, SettingsError};

/// 同時收幾份上報；每份最多 24 MB，免得小主機的記憶體被塞滿
const RECEIVING: usize = 4;
const SECURITY_HEADERS: [(HeaderName, &str); 4] = [
    (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; img-src 'self' data: blob:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
    ),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (header::REFERRER_POLICY, "no-referrer"),
    (header::X_FRAME_OPTIONS, "DENY"),
];

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("要讓其他電腦連進來，第一次請先設 HUB_PASSWORD（至少 8 個字），會建立帳號 admin")]
    NeedPassword,
    #[error(transparent)]
    Store(#[from] store::Error),
    #[error("{0}")]
    Account(String),
}

pub struct App {
    gate: Gate,
    access: Access,
    settings: Settings,
    engine: Arc<Engine>,
    brain: Option<Arc<Brain>>,
    worker: Option<Worker>,
    trainer: Trainer,
    receiving: Semaphore,
}

pub(crate) fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

impl App {
    pub fn new(settings: Settings, store: Store) -> Result<Arc<Self>, StartError> {
        if store.users()?.is_empty() {
            if settings.password().is_empty() {
                if !settings.loopback() {
                    return Err(StartError::NeedPassword);
                }
            } else {
                let password =
                    access::hash_password(settings.password()).map_err(|e| StartError::Account(e.message))?;
                store.add_user("admin", &password, Role::Admin, &[])?;
            }
        }
        let store = Arc::new(store);
        let brain = settings.brain().map(|b| Arc::new(Brain::new(b.clone())));
        let worker = brain.clone().map(|b| Worker::start(Arc::clone(&store), b));
        let options = Options {
            ffmpeg: settings.ffmpeg().clone(),
            public_url: settings.public_url().to_owned(),
        };
        Ok(Arc::new(Self {
            engine: Engine::start(Arc::clone(&store), brain.clone(), options),
            gate: Gate::new(store),
            access: Access::default(),
            trainer: Trainer::new(settings.trainer().to_vec()),
            settings,
            brain,
            worker,
            receiving: Semaphore::new(RECEIVING),
        }))
    }

    /// 會等錄影收尾，要在可以等的執行緒呼叫。
    pub fn stop(&self) {
        if let Some(worker) = &self.worker {
            worker.stop();
        }
        self.engine.stop();
    }
}

/// 忘記密碼時，能碰到這台電腦的人可以重設。
pub fn reset_admin(store: &Store, settings: &Settings, now: i64) -> Result<(), StartError> {
    let password = access::hash_password(settings.password()).map_err(|e| StartError::Account(e.message))?;
    match store.user_password("admin")? {
        Some((user, _)) => store.change_user(user.id, Role::Admin, &[], true, Some(&password))?,
        None => {
            store.add_user("admin", &password, Role::Admin, &[])?;
        }
    }
    Ok(store.note("這台電腦", "重設帳號 admin", "", now)?)
}

pub fn router(app: Arc<App>) -> axum::Router {
    api::routes(&app)
        .layer(from_fn_with_state(Arc::clone(&app), guard))
        .with_state(app)
}

/// 不用登入就能開的：登入頁、網頁檔案、裝置上報（自己有接收碼）。
fn is_open(path: &str) -> bool {
    path == "/login" || path.starts_with("/static/") || path.starts_with("/ingest/")
}

async fn guard(State(app): State<Arc<App>>, mut request: Request, next: Next) -> Response {
    let path = request.uri().path().to_owned();
    let mut response =
        match access::identify(&app.gate, request.method(), request.headers(), app.settings.loopback()).await {
            Err(refusal) => refusal.into_response(),
            Ok(None) if path == "/" => Redirect::to("/login").into_response(),
            Ok(None) if !is_open(&path) => {
                ApiError::new(StatusCode::UNAUTHORIZED, "need_login", "請先登入").into_response()
            }
            Ok(user) => {
                if let Some(user) = user {
                    request.extensions_mut().insert::<User>(user);
                }
                next.run(request).await
            }
        };
    let headers = response.headers_mut();
    for (name, value) in SECURITY_HEADERS {
        headers.insert(name, HeaderValue::from_static(value));
    }
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

/// 服務到按 Ctrl+C 為止。
pub async fn serve(listener: tokio::net::TcpListener, app: Arc<App>) -> std::io::Result<()> {
    let asked_to_stop = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await; // 收不到停止訊號就一直服務，由系統結束程式
        }
    };
    let serving = axum::serve(listener, router(Arc::clone(&app)));
    // 即時畫面的連線不會自己結束，所以不等它們
    tokio::select! {
        done = serving => done?,
        () = asked_to_stop => {}
    }
    tokio::task::spawn_blocking(move || app.stop())
        .await
        .map_err(std::io::Error::other)
}
