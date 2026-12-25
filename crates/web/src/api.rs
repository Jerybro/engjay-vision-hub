use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::body::Body;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use model::{Action, Event, Status, kinds};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::App;
use crate::error::ApiError;

type Shared = State<Arc<App>>;
type Reply<T = Json<Value>> = Result<T, ApiError>;

const MAX_UPLOAD: usize = 24 * 1024 * 1024;
const UPLOAD_TIME: Duration = Duration::from_secs(60);
const PAGE: usize = 50;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn bad(message: &str) -> ApiError {
    ApiError::new(StatusCode::BAD_REQUEST, "bad_input", message)
}

#[derive(Serialize)]
struct Shown {
    id: i64,
    device: String,
    kind: String,
    kind_name: String,
    channel_name: String,
    happened_at: i64,
    received_at: i64,
    has_image: bool,
    image_note: String,
    areas: Vec<model::Area>,
    status: Status,
    status_name: &'static str,
    handled_at: Option<i64>,
    verdict: model::Verdict,
    verdict_name: &'static str,
    verdict_reason: String,
    verdict_model: String,
    caption: String,
    actions: Vec<Action>,
}

fn show(e: Event, actions: Vec<Action>) -> Shown {
    Shown {
        id: e.id,
        device: e.device,
        kind_name: kinds::name(&e.kind).to_owned(),
        kind: e.kind,
        channel_name: e.channel_name,
        happened_at: e.happened_at,
        received_at: e.received_at,
        has_image: e.image.is_some(),
        image_note: e.image_note,
        areas: e.areas,
        status: e.status,
        status_name: e.status.label(),
        handled_at: e.handled_at,
        verdict: e.verdict,
        verdict_name: e.verdict.label(),
        verdict_reason: e.verdict_reason,
        verdict_model: e.verdict_model,
        caption: e.caption,
        actions,
    }
}

// ---- 登入 ----

#[derive(Deserialize)]
pub struct Login {
    password: String,
}

pub async fn login(State(app): Shared, body: Result<Json<Login>, JsonRejection>) -> Reply<Response> {
    let cookie = app.access.login(&body?.password)?;
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({"ok": true}))).into_response())
}

// ---- 裝置上報 ----

async fn device(app: &App, token: String) -> Reply<i64> {
    let found = app.gate.run(move |s| s.device_by_token(&token)).await?;
    found.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "bad_token", "接收碼不對"))
}

/// 裝置「測試連線」會打這個。
pub async fn ingest_test(State(app): Shared, Path(token): Path<String>) -> Reply {
    device(&app, token).await?;
    Ok(Json(json!({"code": 0, "message": "連線正常"})))
}

pub async fn ingest(State(app): Shared, Path(token): Path<String>, body: Body) -> Reply {
    let id = device(&app, token).await?; // 先認接收碼，才肯收大檔
    let busy = || ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "busy", "正在關閉，請稍後再送");
    let _place = app.receiving.acquire().await.map_err(|_closed| busy())?;
    let upload = tokio::time::timeout(UPLOAD_TIME, axum::body::to_bytes(body, MAX_UPLOAD)).await;
    let Ok(Ok(bytes)) = upload else {
        return Err(ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "too_big",
            "內容超過 24 MB、太慢或中途斷線",
        ));
    };
    let receipt = app.gate.run(move |s| ingest::receive(s, id, &bytes, now())).await?;
    Ok(Json(
        json!({"code": 0, "saved": receipt.saved, "repeated": receipt.repeated, "pending": receipt.pending}),
    ))
}

// ---- 警報 ----

#[derive(Deserialize)]
pub struct Search {
    #[serde(default)]
    q: String,
    status: Option<Status>,
    /// 上一頁給的 next：「時間-編號」
    before: Option<String>,
}

pub async fn events(State(app): Shared, asked: Result<Query<Search>, QueryRejection>) -> Reply {
    let Query(Search { q, status, before }) = asked?;
    if q.chars().count() > 200 {
        return Err(bad("搜尋最多 200 個字"));
    }
    let cursor = match before {
        None => None,
        Some(text) => {
            let parts = text
                .split_once('-')
                .and_then(|(at, id)| Some((at.parse().ok()?, id.parse().ok()?)));
            Some(parts.ok_or_else(|| bad("翻頁位置不對"))?)
        }
    };
    app.gate
        .run(move |s| {
            let mut query = search::parse(&q, now(), s.zone(), &s.channel_names()?);
            if let Some(status) = status {
                query.filter.statuses = vec![status];
            }
            let mut items = s.events(&query.filter, PAGE + 1, cursor)?;
            let more = items.len() > PAGE;
            items.truncate(PAGE);
            let next = items
                .last()
                .filter(|_| more)
                .map(|e| format!("{}-{}", e.happened_at, e.id));
            let total = s.count(&query.filter)?;
            let items: Vec<Shown> = items.into_iter().map(|e| show(e, Vec::new())).collect();
            Ok::<_, store::Error>(Json(
                json!({"understood": query.understood, "total": total, "items": items, "next": next}),
            ))
        })
        .await
}

pub async fn event(State(app): Shared, Path(id): Path<i64>) -> Reply<Json<impl Serialize>> {
    app.gate
        .run(move |s| Ok::<_, store::Error>(Json(show(s.event(id)?, s.actions(id)?))))
        .await
}

pub async fn image(State(app): Shared, Path(id): Path<i64>) -> Reply<impl IntoResponse> {
    let (data, kind) = app
        .gate
        .run(move |s| {
            let path = s.image_path(id)?;
            let kind = if path.extension().is_some_and(|x| x == "png") {
                "image/png"
            } else {
                "image/jpeg"
            };
            Ok::<_, store::Error>((std::fs::read(path)?, kind))
        })
        .await?;
    Ok((
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        data,
    ))
}

#[derive(Deserialize)]
pub struct Handling {
    /// 使用者按下時看到的狀態
    expected: Status,
    status: Status,
    who: String,
    #[serde(default)]
    note: String,
}

pub async fn handle(
    State(app): Shared,
    Path(id): Path<i64>,
    body: Result<Json<Handling>, JsonRejection>,
) -> Reply<Json<impl Serialize>> {
    let Json(Handling {
        expected,
        status,
        who,
        note,
    }) = body?;
    let (who, note) = (who.trim().to_owned(), note.trim().to_owned());
    if who.is_empty() || who.chars().count() > 40 {
        return Err(bad("請填處理人（40 個字以內）"));
    }
    if note.chars().count() > 1000 {
        return Err(bad("備註最多 1000 個字"));
    }
    app.gate
        .run(move |s| {
            s.handle(id, expected, status, &who, &note, now())?;
            Ok::<_, store::Error>(Json(show(s.event(id)?, s.actions(id)?)))
        })
        .await
}

// ---- 報表 ----

#[derive(Deserialize)]
pub struct Span {
    first: NaiveDate,
    last: NaiveDate,
}

fn span(asked: Result<Query<Span>, QueryRejection>) -> Reply<(NaiveDate, NaiveDate)> {
    let Query(Span { first, last }) = asked?;
    if first > last || (last - first).num_days() > 366 {
        return Err(bad("日期要由早到晚，最多一年"));
    }
    Ok((first, last))
}

pub async fn report(State(app): Shared, asked: Result<Query<Span>, QueryRejection>) -> Reply<Json<impl Serialize>> {
    let (first, last) = span(asked)?;
    app.gate.run(move |s| report::summary(s, first, last)).await.map(Json)
}

pub async fn report_csv(State(app): Shared, asked: Result<Query<Span>, QueryRejection>) -> Reply<impl IntoResponse> {
    let (first, last) = span(asked)?;
    let data = app.gate.run(move |s| report::csv(s, first, last)).await?;
    let name = format!("attachment; filename=\"alarms_{first}_{last}.csv\"");
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (header::CONTENT_DISPOSITION, name),
        ],
        data,
    ))
}

// ---- 連線狀態 ----

pub async fn system(State(app): Shared) -> Reply {
    let problem = app.worker.as_ref().map(verify::Worker::problem);
    let model = app.settings.vlm().map(|v| v.model.clone());
    app.gate
        .run(move |s| {
            let (waiting, failed) = s.verify_counts()?;
            Ok::<_, store::Error>(Json(json!({
                "devices": s.devices()?, "pending": s.pending(50)?, "zone": s.zone().name(),
                "today": s.day_hour(now()).0,
                "ai": {"model": model, "problem": problem, "waiting": waiting, "failed": failed},
            })))
        })
        .await
}

pub async fn retry(State(app): Shared) -> Reply {
    let count = app.gate.run(|s| s.retry_failed()).await?;
    Ok(Json(json!({"count": count})))
}
