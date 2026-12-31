//! 用文字找影片、摘要、問答、試看圖步驟。

use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::response::Response;
use brain::{Brain, answers, asks, passes};
use model::Step;
use serde::Deserialize;
use serde_json::json;

use super::{Reply, Shared, Who, camera, cameras, picture};
use crate::error::ApiError;
use crate::{App, now};

fn thinker(app: &App) -> Reply<Arc<Brain>> {
    app.brain.clone().ok_or_else(|| {
        ApiError::new(
            axum::http::StatusCode::CONFLICT,
            "no_model",
            "還沒設定看圖模型，這個功能不能用",
        )
    })
}

fn sized(text: &str) -> Reply<()> {
    if (1..=500).contains(&text.trim().chars().count()) {
        Ok(())
    } else {
        Err(ApiError::bad("請輸入 1 到 500 個字"))
    }
}

#[derive(Deserialize)]
pub struct Search {
    #[serde(default)]
    q: String,
    camera: Option<i64>,
}

pub async fn scenes(State(app): Shared, Who(user): Who, asked: Result<Query<Search>, QueryRejection>) -> Reply {
    let Query(Search { q, camera: one }) = asked?;
    if q.chars().count() > 500 {
        return Err(ApiError::bad("最多 500 個字"));
    }
    let brain = app.brain.clone();
    app.gate
        .run(move |s| {
            let mut visible: assist::Visible = cameras(s, &user)?.into_iter().map(|(id, c)| (id, c.name)).collect();
            visible.retain(|id, _| one.is_none_or(|c| c == *id));
            let (understood, items) = assist::find(s, brain.as_deref(), &q, &visible, now(), 60)?;
            Ok::<_, assist::Error>(Json(json!({"understood": understood, "items": items})))
        })
        .await
}

pub async fn scene_image(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply<Response> {
    app.gate
        .run(move |s| {
            let scene = s.scene(id)?;
            camera(s, &user, scene.camera)?;
            picture(s.scene_file(&scene.image))
        })
        .await
}

#[derive(Deserialize)]
pub struct Question {
    question: String,
}

pub async fn ask(State(app): Shared, Who(user): Who, body: Result<Json<Question>, JsonRejection>) -> Reply {
    let Json(Question { question }) = body?;
    sized(&question)?;
    let brain = thinker(&app)?;
    app.gate
        .run(move |s| {
            let visible = cameras(s, &user)?.into_iter().map(|(id, c)| (id, c.name)).collect();
            let answer = assist::answer(s, &brain, &question, &visible, !user.everywhere(), now())?;
            Ok::<_, assist::Error>(Json(json!(answer)))
        })
        .await
}

#[derive(Deserialize)]
pub struct Span {
    camera: Option<i64>,
    from: i64,
    to: i64,
}

pub async fn digest(State(app): Shared, Who(user): Who, body: Result<Json<Span>, JsonRejection>) -> Reply {
    let Json(Span { camera: one, from, to }) = body?;
    if to <= from || to - from > 32 * 86_400 {
        return Err(ApiError::bad("時間範圍最多 31 天"));
    }
    let brain = thinker(&app)?;
    app.gate
        .run(move |s| {
            let mut visible: assist::Visible = cameras(s, &user)?.into_iter().map(|(id, c)| (id, c.name)).collect();
            visible.retain(|id, _| one.is_none_or(|c| c == *id));
            let only = one.is_some() || !user.everywhere();
            Ok::<_, assist::Error>(Json(json!(assist::digest(s, &brain, &visible, only, from, to)?)))
        })
        .await
}

#[derive(Deserialize)]
pub struct Trial {
    camera: i64,
    step: Step,
}

/// 用現在的畫面試問一次，看模型怎麼答、會不會成立。
pub async fn try_step(State(app): Shared, Who(user): Who, body: Result<Json<Trial>, JsonRejection>) -> Reply {
    let Json(Trial { camera: id, step }) = body?;
    let (brain, frame) = (thinker(&app)?, app.engine.latest(id));
    app.gate
        .run(move |s| {
            let place = camera(s, &user, id)?.name;
            let frame = frame.ok_or_else(|| ApiError::missing("目前的畫面"))?;
            let text = brain.ask(&asks(&step, &place), &[&frame.jpeg], 800)?;
            let got = answers(&step.keys, &text)?;
            Ok::<_, ApiError>(Json(json!({"passes": passes(&step.pass, &got), "answers": got})))
        })
        .await
}
