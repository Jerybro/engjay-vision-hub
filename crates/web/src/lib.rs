//! 網頁與 API。只負責把下面各層接起來。

mod access;
mod api;
mod error;
mod gate;
mod pages;
mod settings;

use std::sync::Arc;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderName, HeaderValue, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use store::Store;
use tokio::sync::Semaphore;
use verify::{Vlm, Worker};

use access::Access;
use gate::Gate;
pub use settings::{Settings, SettingsError};

const SMALL_BODY: usize = 64 * 1024;
/// 同時收幾份上報；每份最多 24 MB，免得小主機的記憶體被塞滿
const RECEIVING: usize = 4;
const SECURITY_HEADERS: [(HeaderName, &str); 4] = [
    (
        header::CONTENT_SECURITY_POLICY,
        "default-src 'self'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
    ),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (header::REFERRER_POLICY, "no-referrer"),
    (header::X_FRAME_OPTIONS, "DENY"),
];

pub struct App {
    gate: Gate,
    access: Access,
    settings: Settings,
    worker: Option<Worker>,
    receiving: Semaphore,
}

impl App {
    pub fn new(settings: Settings, store: Store) -> store::Result<Arc<Self>> {
        let store = Arc::new(store);
        let worker = settings
            .vlm()
            .map(|v| Worker::start(Arc::clone(&store), Arc::new(Vlm::new(&v.url, &v.model, &v.key))));
        let access = Access::new(settings.password())?;
        Ok(Arc::new(Self {
            gate: Gate::new(store),
            access,
            settings,
            worker,
            receiving: Semaphore::new(RECEIVING),
        }))
    }

    pub fn stop(&self) {
        if let Some(worker) = &self.worker {
            worker.stop();
        }
    }
}

pub fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/", get(pages::home))
        .route("/login", get(pages::login).post(api::login))
        .route("/static/{name}", get(pages::file))
        .route("/ingest/{token}", get(api::ingest_test).post(api::ingest))
        .route("/api/events", get(api::events))
        .route("/api/events/{id}", get(api::event))
        .route("/api/events/{id}/image", get(api::image))
        .route("/api/events/{id}/handle", post(api::handle))
        .route("/api/report", get(api::report))
        .route("/api/report.csv", get(api::report_csv))
        .route("/api/system", get(api::system))
        .route("/api/verify/retry", post(api::retry))
        .layer(DefaultBodyLimit::max(SMALL_BODY))
        .layer(from_fn_with_state(Arc::clone(&app), guard))
        .with_state(app)
}

async fn guard(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let fixed = request.uri().path().starts_with("/static/");
    let mut response = match app.access.check(&request, app.settings.local_only()) {
        Ok(()) => next.run(request).await,
        Err(refusal) => refusal.into_response(),
    };
    let headers = response.headers_mut();
    for (name, value) in SECURITY_HEADERS {
        headers.insert(name, HeaderValue::from_static(value));
    }
    if !fixed && !headers.contains_key(header::CACHE_CONTROL) {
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
    axum::serve(listener, router(Arc::clone(&app)))
        .with_graceful_shutdown(asked_to_stop)
        .await?;
    app.stop();
    Ok(())
}
