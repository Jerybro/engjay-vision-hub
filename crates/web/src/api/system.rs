//! 系統狀態、裝置登記、通知紀錄。

use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use engine::{Eyes, message};
use model::{Area, Channel, Event, Severity, Status, Verdict};
use serde::Deserialize;
use serde_json::json;

use super::{Reply, Shared, Who};
use crate::error::ApiError;
use crate::now;

pub async fn state(State(app): Shared, Who(user): Who) -> Reply {
    let problem = app.worker.as_ref().map(verify::Worker::problem);
    let model = app.brain.as_ref().map(|b| b.model().to_owned());
    let meaning = app.brain.as_ref().is_some_and(|b| b.can_embed());
    let eyes = match app.engine.eyes() {
        Eyes::None => json!({"state": "none", "runtime": app.settings.onnx_runtime().is_some()}),
        Eyes::Ready { id, detector } => {
            json!({"state": "ready", "id": id, "device": detector.device, "classes": detector.classes()})
        }
        Eyes::Broken { id, problem } => json!({"state": "broken", "id": id, "problem": problem}),
    };
    let (problems, machine) = (app.engine.problems(), app.engine.machine());
    app.gate
        .run(move |s| {
            let (waiting, failed) = s.verify_counts()?;
            // 看不懂的原始內容可能來自別的地點，只給看得到全部的人
            let all = user.everywhere();
            let pending = if all { s.pending(50)? } else { Vec::new() };
            let devices = if all { s.devices()? } else { Vec::new() };
            Ok::<_, store::Error>(Json(json!({
                "devices": devices, "pending": pending, "eyes": eyes, "problems": problems, "machine": machine,
                "ai": {"model": model, "meaning": meaning, "problem": problem, "waiting": waiting, "failed": failed},
            })))
        })
        .await
}

#[derive(Deserialize)]
pub struct Named {
    name: String,
}

/// 登記一台裝置；接收碼只在這時候給一次。
pub async fn add_device(State(app): Shared, Who(user): Who, body: Result<Json<Named>, JsonRejection>) -> Reply {
    let Json(Named { name }) = body?;
    let name = name.trim().to_owned();
    if !(1..=40).contains(&name.chars().count()) {
        return Err(ApiError::bad("名稱要 1 到 40 個字"));
    }
    app.gate
        .run(move |s| {
            let token = s.add_device(&name, now())?;
            s.note(&user.name, "登記裝置", &name, now())?;
            Ok::<_, store::Error>(Json(json!({"path": format!("/ingest/{token}")})))
        })
        .await
}

pub async fn retry(State(app): Shared, Who(_): Who) -> Reply {
    let count = app.gate.run(|s| s.retry_failed()).await?;
    Ok(Json(json!({"count": count})))
}

pub async fn notices(State(app): Shared, Who(_): Who) -> Reply {
    app.gate
        .run(|s| Ok::<_, store::Error>(Json(json!(s.notices(100)?))))
        .await
}

/// 送一則測試通知。內容寫明是測試。
pub async fn test_channel(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply {
    let link = app.settings.public_url().to_owned();
    app.gate
        .run(move |s| {
            let channel = s.doc::<Channel>(id)?.body;
            let sample = Event {
                id: 0,
                device: "測試".into(),
                camera: None,
                task: None,
                severity: Severity::Low,
                detail: format!("這是 {} 送出的測試通知，不是真的警報。", user.name),
                kind: "測試通知".into(),
                channel_id: String::new(),
                channel_name: "視覺平台".into(),
                happened_at: now(),
                received_at: now(),
                image: None,
                image_note: String::new(),
                areas: Vec::<Area>::new(),
                status: Status::Open,
                handled_at: None,
                verdict: Verdict::None,
                verdict_reason: String::new(),
                caption: String::new(),
                verdict_model: String::new(),
            };
            let time = s.local(now()).format("%Y-%m-%d %H:%M:%S").to_string();
            notify::send(&channel.net, &message(&sample, &time, &link)).map_err(|e| ApiError::bad(e.to_string()))?;
            s.note(&user.name, "測試通知", &channel.name, now())?;
            Ok::<_, ApiError>(Json(json!({"ok": true})))
        })
        .await
}
