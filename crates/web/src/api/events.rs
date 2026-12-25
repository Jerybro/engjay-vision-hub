//! 裝置上報、警報、報表。

use std::collections::BTreeMap;
use std::time::Duration;

use axum::Json;
use axum::body::Body;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::NaiveDate;
use model::{Action, Event, Severity, Status, User, kinds};
use serde::{Deserialize, Serialize};
use serde_json::json;
use store::{Filter, Store};

use super::{Reply, Shared, Who, allowed, cameras, picture};
use crate::error::ApiError;
use crate::{App, now};

const MAX_UPLOAD: usize = 24 * 1024 * 1024;
const UPLOAD_TIME: Duration = Duration::from_secs(60);
const PAGE: usize = 50;

#[derive(Serialize)]
pub struct Shown {
    id: i64,
    device: String,
    camera: Option<i64>,
    task: Option<i64>,
    severity: Severity,
    severity_name: &'static str,
    detail: String,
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
        camera: e.camera,
        task: e.task,
        severity: e.severity,
        severity_name: e.severity.label(),
        detail: e.detail,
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

/// 這個人看得到的那一筆；看不到就當作沒有。
pub fn visible(store: &Store, user: &User, id: i64) -> Reply<Event> {
    let event = store.event(id)?;
    match allowed(store, user)? {
        Some(mine) if !event.camera.is_some_and(|c| mine.contains(&c)) => Err(ApiError::missing("這筆警報")),
        _ => Ok(event),
    }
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

/// 每頁右上角的數字：未處理幾筆、最新一筆是誰。
pub async fn pulse(State(app): Shared, Who(user): Who) -> Reply {
    app.gate
        .run(move |s| {
            let mine = Filter {
                cameras: allowed(s, &user)?,
                ..Filter::default()
            };
            let latest = s.events(&mine, 1, None)?.pop().map(|e| show(e, Vec::new()));
            let mut by_camera: BTreeMap<i64, i64> = s.open_by_camera()?.into_iter().collect();
            by_camera.retain(|c, _| mine.cameras.as_ref().is_none_or(|all| all.contains(c)));
            let open = Filter {
                statuses: vec![Status::Open],
                ..mine
            };
            let urgent = Filter {
                severities: vec![Severity::High],
                ..open.clone()
            };
            let (open, urgent) = (s.count(&open)?, s.count(&urgent)?);
            Ok::<_, store::Error>(Json(
                json!({"open": open, "urgent": urgent, "latest": latest, "by_camera": by_camera}),
            ))
        })
        .await
}

#[derive(Deserialize)]
pub struct Search {
    #[serde(default)]
    q: String,
    status: Option<Status>,
    severity: Option<Severity>,
    camera: Option<i64>,
    task: Option<i64>,
    /// 上一頁給的 next：「時間-編號」
    before: Option<String>,
}

pub async fn list(State(app): Shared, Who(user): Who, asked: Result<Query<Search>, QueryRejection>) -> Reply {
    let Query(asked) = asked?;
    if asked.q.chars().count() > 200 {
        return Err(ApiError::bad("搜尋最多 200 個字"));
    }
    let cursor = match &asked.before {
        None => None,
        Some(text) => {
            let parts = text
                .split_once('-')
                .and_then(|(at, id)| Some((at.parse().ok()?, id.parse().ok()?)));
            Some(parts.ok_or_else(|| ApiError::bad("翻頁位置不對"))?)
        }
    };
    app.gate
        .run(move |s| {
            let mine = allowed(s, &user)?;
            let names = if mine.is_none() {
                s.channel_names()?
            } else {
                cameras(s, &user)?.into_values().map(|c| c.name).collect()
            };
            let mut query = search::parse(&asked.q, now(), s.zone(), &names);
            query.filter.cameras = match (mine, asked.camera) {
                (None, one) => one.map(|c| vec![c]),
                (Some(all), None) => Some(all),
                (Some(all), Some(one)) => Some(all.into_iter().filter(|c| *c == one).collect()),
            };
            query.filter.task = asked.task;
            if let Some(status) = asked.status {
                query.filter.statuses = vec![status];
            }
            if let Some(severity) = asked.severity {
                query.filter.severities = vec![severity];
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

pub async fn one(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply<Json<Shown>> {
    app.gate
        .run(move |s| Ok::<_, ApiError>(Json(show(visible(s, &user, id)?, s.actions(id)?))))
        .await
}

#[derive(Deserialize)]
pub struct Picked {
    /// 警報編號，用逗號分開
    ids: String,
}

/// 挑幾筆警報，連影像一起下載。
pub async fn pack(State(app): Shared, Who(user): Who, Query(picked): Query<Picked>) -> Reply<Response> {
    let ids: Vec<i64> = picked.ids.split(',').filter_map(|id| id.parse().ok()).collect();
    if ids.is_empty() || ids.len() > PAGE * 2 {
        return Err(ApiError::bad(format!("一次可以下載 1 到 {} 筆", PAGE * 2)));
    }
    let bytes = app
        .gate
        .run(move |s| {
            let events = ids
                .iter()
                .map(|id| visible(s, &user, *id))
                .collect::<Result<Vec<_>, _>>()?;
            Ok::<_, ApiError>(report::pack(s, &events)?)
        })
        .await?;
    let head = [
        (header::CONTENT_TYPE, "application/zip"),
        (header::CONTENT_DISPOSITION, "attachment; filename=\"events.zip\""),
    ];
    Ok((head, bytes).into_response())
}

pub async fn image(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply<Response> {
    app.gate
        .run(move |s| {
            visible(s, &user, id)?;
            picture(s.image_path(id)?)
        })
        .await
}

#[derive(Deserialize)]
pub struct Handling {
    /// 使用者按下時看到的狀態
    expected: Status,
    status: Status,
    #[serde(default)]
    note: String,
}

pub async fn handle(
    State(app): Shared,
    Who(user): Who,
    Path(id): Path<i64>,
    body: Result<Json<Handling>, JsonRejection>,
) -> Reply<Json<Shown>> {
    let Json(asked) = body?;
    let note = asked.note.trim().to_owned();
    if note.chars().count() > 1000 {
        return Err(ApiError::bad("備註最多 1000 個字"));
    }
    app.gate
        .run(move |s| {
            visible(s, &user, id)?;
            s.handle(id, asked.expected, asked.status, &user.name, &note, now())?;
            Ok::<_, ApiError>(Json(show(s.event(id)?, s.actions(id)?)))
        })
        .await
}

#[derive(Deserialize)]
pub struct Many {
    ids: Vec<i64>,
    status: Status,
}

/// 一次處理很多筆；只動還沒處理的，別人剛處理過的跳過並回報。
pub async fn handle_many(State(app): Shared, Who(user): Who, body: Result<Json<Many>, JsonRejection>) -> Reply {
    let Json(asked) = body?;
    if asked.ids.is_empty() || asked.ids.len() > 500 || asked.status == Status::Open {
        return Err(ApiError::bad("一次選 1 到 500 筆，並選一個判斷"));
    }
    app.gate
        .run(move |s| {
            let (mut done, mut skipped) = (0, 0);
            for id in asked.ids {
                visible(s, &user, id)?;
                match s.handle(id, Status::Open, asked.status, &user.name, "整批處理", now()) {
                    Ok(()) => done += 1,
                    Err(store::Error::Changed) => skipped += 1,
                    Err(other) => return Err(other.into()),
                }
            }
            Ok::<_, ApiError>(Json(json!({"done": done, "skipped": skipped})))
        })
        .await
}

// ---- 報表 ----

#[derive(Deserialize)]
pub struct Span {
    first: NaiveDate,
    last: NaiveDate,
    site: Option<i64>,
}

fn span(asked: Result<Query<Span>, QueryRejection>) -> Reply<Span> {
    let Query(span) = asked?;
    if span.first > span.last || (span.last - span.first).num_days() > 366 {
        return Err(ApiError::bad("日期要由早到晚，最多一年"));
    }
    Ok(span)
}

fn base(store: &Store, user: &User, site: Option<i64>) -> store::Result<Filter> {
    let cameras = match site {
        None => allowed(store, user)?,
        Some(site) => Some(
            cameras(store, user)?
                .into_iter()
                .filter(|(_, c)| c.site == site)
                .map(|(id, _)| id)
                .collect(),
        ),
    };
    Ok(Filter {
        cameras,
        ..Filter::default()
    })
}

pub async fn report(
    State(app): Shared,
    Who(user): Who,
    asked: Result<Query<Span>, QueryRejection>,
) -> Reply<Json<report::Summary>> {
    let span = span(asked)?;
    app.gate
        .run(move |s| report::summary(s, span.first, span.last, &base(s, &user, span.site)?))
        .await
        .map(Json)
}

pub async fn report_csv(
    State(app): Shared,
    Who(user): Who,
    asked: Result<Query<Span>, QueryRejection>,
) -> Reply<impl IntoResponse> {
    let span = span(asked)?;
    let name = format!("attachment; filename=\"alarms_{}_{}.csv\"", span.first, span.last);
    let data = app
        .gate
        .run(move |s| report::csv(s, span.first, span.last, &base(s, &user, span.site)?))
        .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (header::CONTENT_DISPOSITION, name),
        ],
        data,
    ))
}

/// 過線計數：每個任務、每小時、兩個方向。
pub async fn crossings(State(app): Shared, Who(user): Who, asked: Result<Query<Span>, QueryRejection>) -> Reply {
    let span = span(asked)?;
    app.gate
        .run(move |s| {
            let mine = cameras(s, &user)?;
            let end = span.last.succ_opt().unwrap_or(span.last);
            let mut rows = s.crossings(s.midnight(span.first), s.midnight(end))?;
            rows.retain(|r| {
                mine.get(&r.camera)
                    .is_some_and(|c| span.site.is_none_or(|site| c.site == site))
            });
            let shown = rows.into_iter().map(|r| {
                let (date, hour) = s.day_hour(r.hour);
                json!({"task": r.task, "camera": r.camera, "date": date, "hour": hour, "to_right": r.to_right, "to_left": r.to_left})
            });
            Ok::<_, store::Error>(Json(json!(shown.collect::<Vec<_>>())))
        })
        .await
}
