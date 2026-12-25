//! 即時畫面、錄影回放、剪片段。

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, Request, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use engine::Eyes;
use media::{Piece, Source, export, snapshot};
use model::{Camera, Clip, docs::hide_password};
use serde::Deserialize;
use serde_json::json;
use tokio_stream::wrappers::ReceiverStream;

use super::{Reply, Shared, Who, camera, cameras, file, receive};
use crate::error::ApiError;
use crate::now;

/// 一條即時連線最久多長；到了畫面會自己重接，順便重新檢查權限
const LIVE: Duration = Duration::from_secs(600);
const MOST_CAMERAS: usize = 64;
const VIDEO: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Deserialize)]
pub struct Which {
    cameras: String,
}

/// 多台攝影機共用一條連線。一段一段送：攝影機編號（4 位元組）、長度（4 位元組）、JPEG；長度 0 代表斷線。
pub async fn live(State(app): Shared, Who(user): Who, asked: Result<Query<Which>, QueryRejection>) -> Reply<Response> {
    let Query(asked) = asked?;
    let wanted: Vec<i64> = asked
        .cameras
        .split(',')
        .filter_map(|c| c.parse().ok())
        .take(MOST_CAMERAS)
        .collect();
    let mine = app.gate.run(move |s| cameras(s, &user)).await?;
    let wanted: Vec<i64> = wanted.into_iter().filter(|c| mine.contains_key(c)).collect();
    let (send, receive) = tokio::sync::mpsc::channel::<Result<Bytes, std::convert::Infallible>>(2);
    tokio::spawn(async move {
        let started = Instant::now();
        let mut last: BTreeMap<i64, i64> = BTreeMap::new();
        while started.elapsed() < LIVE && !send.is_closed() {
            for id in &wanted {
                // 每次都重新拿：攝影機改設定重開後，換成新的那一個。對方收得慢就跳過中間的畫面，不會越積越多
                let frame = app.engine.latest(*id);
                let at = frame.as_ref().map_or(0, |f| f.at);
                if last.insert(*id, at) == Some(at) {
                    continue;
                }
                let jpeg = frame.as_ref().map_or(&[][..], |f| &f.jpeg);
                let mut part = Vec::with_capacity(jpeg.len() + 8);
                part.extend((*id as u32).to_le_bytes());
                part.extend((jpeg.len() as u32).to_le_bytes());
                part.extend(jpeg);
                if send.send(Ok(part.into())).await.is_err() {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    });
    Ok((
        [(header::CONTENT_TYPE, "application/octet-stream")],
        Body::from_stream(ReceiverStream::new(receive)),
    )
        .into_response())
}

pub async fn health(State(app): Shared, Who(user): Who) -> Reply {
    let mut all = app.engine.health();
    let mine = app.gate.run(move |s| cameras(s, &user)).await?;
    all.retain(|id, _| mine.contains_key(id));
    Ok(Json(json!(all)))
}

pub async fn frame(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply<Response> {
    app.gate.run(move |s| camera(s, &user, id)).await?;
    let frame = app.engine.latest(id).ok_or_else(|| ApiError::missing("目前的畫面"))?;
    Ok(([(header::CONTENT_TYPE, "image/jpeg")], frame.jpeg.clone()).into_response())
}

/// 目前的模型在這台攝影機的現在畫面上看到什麼；設定任務時用。
pub async fn found(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply {
    let (frame, eyes) = (app.engine.latest(id), app.engine.eyes());
    app.gate
        .run(move |s| {
            camera(s, &user, id)?;
            let frame = frame.ok_or_else(|| ApiError::missing("目前的畫面"))?;
            let Eyes::Ready { detector, .. } = eyes else {
                return Err(ApiError::bad("還沒有可以用的偵測模型"));
            };
            let picture = image::load_from_memory(&frame.jpeg).map_err(detect::Error::from)?;
            let found = detector.find(&picture, 0.25)?;
            let items: Vec<_> = found
                .iter()
                .map(|f| json!({"label": f.label, "score": f.score, "area": f.area}))
                .collect();
            Ok(Json(json!(items)))
        })
        .await
}

#[derive(Deserialize)]
pub struct Address {
    url: String,
    /// 已經存在的攝影機；位址沒改（還是星號）就用存起來的
    camera: Option<i64>,
}

/// 試連一次，成功就回傳看到的畫面。
pub async fn test(State(app): Shared, Who(user): Who, body: Result<Json<Address>, JsonRejection>) -> Reply {
    let Json(asked) = body?;
    let ffmpeg = app.settings.ffmpeg().clone();
    app.gate
        .run(move |s| {
            let known = asked.camera.map(|id| camera(s, &user, id)).transpose()?;
            let url = known
                .map(|c| c.url)
                .filter(|u| hide_password(u) == asked.url)
                .unwrap_or(asked.url);
            let source = Source::parse(&url, &s.folder().join("videos"))
                .ok_or_else(|| ApiError::bad("影像位址要用 rtsp:// 或 http:// 開頭"))?;
            let picture = snapshot(&ffmpeg, &source)?;
            Ok::<_, ApiError>(Json(
                json!({"image": format!("data:image/jpeg;base64,{}", BASE64_STANDARD.encode(picture))}),
            ))
        })
        .await
}

#[derive(Deserialize)]
pub struct Range {
    camera: i64,
    from: i64,
    to: i64,
}

pub async fn recordings(State(app): Shared, Who(user): Who, asked: Result<Query<Range>, QueryRejection>) -> Reply {
    let Query(Range { camera: id, from, to }) = asked?;
    if to <= from || to - from > 32 * 86_400 {
        return Err(ApiError::bad("時間範圍最多 31 天"));
    }
    app.gate
        .run(move |s| {
            camera(s, &user, id)?;
            Ok::<_, ApiError>(Json(json!(s.recordings(id, from, to)?)))
        })
        .await
}

pub async fn recording(State(app): Shared, Who(user): Who, Path(id): Path<i64>, request: Request) -> Reply<Response> {
    let path = app
        .gate
        .run(move |s| {
            let recording = s.recording(id)?;
            camera(s, &user, recording.camera)?;
            Ok::<_, ApiError>(s.recording_file(&recording.file))
        })
        .await?;
    file(path, request, None).await
}

#[derive(Deserialize)]
pub struct Cut {
    name: String,
    #[serde(flatten)]
    range: Range,
}

/// 剪一段另外保留，不會被自動清掉。
pub async fn clip(State(app): Shared, Who(user): Who, body: Result<Json<Cut>, JsonRejection>) -> Reply {
    let Json(Cut { name, range }) = body?;
    let ffmpeg = app.settings.ffmpeg().clone();
    app.gate
        .run(move |s| {
            let mut clip = Clip {
                name,
                camera: range.camera,
                start: range.from,
                end: range.to,
                file: String::new(),
                who: user.name.clone(),
            };
            model::Doc::check(&clip).map_err(ApiError::bad)?;
            camera(s, &user, range.camera)?;
            let pieces: Vec<Piece> = s
                .recordings(range.camera, range.from, range.to)?
                .into_iter()
                .map(|r| Piece {
                    file: s.recording_file(&r.file),
                    start: r.start,
                    end: r.end,
                })
                .collect();
            if pieces.is_empty() {
                return Err(ApiError::bad("這段時間沒有錄影"));
            }
            clip.file = format!("{}-{}-{}.mp4", range.camera, range.from, now());
            export(
                &ffmpeg,
                &pieces,
                range.from,
                range.to,
                &s.folder().join("clips").join(&clip.file),
            )?;
            let id = s.add_doc(&clip, now())?;
            s.note(&user.name, "剪影片片段", &clip.name, now())?;
            Ok::<_, ApiError>(Json(json!({"id": id})))
        })
        .await
}

pub async fn clip_video(State(app): Shared, Who(user): Who, Path(id): Path<i64>, request: Request) -> Reply<Response> {
    let path = app
        .gate
        .run(move |s| {
            let clip = s.doc::<Clip>(id)?.body;
            if !user.everywhere() {
                camera(s, &user, clip.camera)?;
            }
            Ok::<_, ApiError>(s.folder().join("clips").join(&clip.file))
        })
        .await?;
    let download = request.uri().query().is_some_and(|q| q == "download");
    file(path, request, download.then(|| format!("clip-{id}.mp4"))).await
}

fn plain_name(name: &str) -> bool {
    let known = [".mp4", ".mkv", ".mov", ".avi"]
        .iter()
        .any(|x| name.to_ascii_lowercase().ends_with(x));
    known
        && name.len() <= 100
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

/// 上傳影片，之後可以當成一台攝影機循環播放。
pub async fn upload_video(State(app): Shared, Who(user): Who, Path(name): Path<String>, body: Body) -> Reply {
    if !plain_name(&name) {
        return Err(ApiError::bad(
            "檔名只能用英文、數字、-、_，副檔名要是 mp4、mkv、mov、avi",
        ));
    }
    let target = app.settings.data().join("videos").join(&name);
    if tokio::fs::try_exists(&target).await? {
        return Err(ApiError::bad("已經有同名的影片"));
    }
    receive(body, target, VIDEO).await?;
    let url = format!("video:{name}");
    app.gate
        .run(move |s| s.note(&user.name, "上傳影片", &name, now()))
        .await?;
    Ok(Json(json!({"url": url})))
}

pub async fn videos(State(app): Shared, Who(_): Who) -> Reply {
    app.gate
        .run(move |s| {
            let used: Vec<String> = s.docs::<Camera>()?.into_iter().map(|c| c.body.url).collect();
            let mut all = Vec::new();
            for entry in std::fs::read_dir(s.folder().join("videos"))? {
                let entry = entry?;
                let name = entry.file_name().to_string_lossy().into_owned();
                if plain_name(&name) {
                    all.push(json!({"name": name, "bytes": entry.metadata()?.len(), "used": used.contains(&format!("video:{name}"))}));
                }
            }
            Ok::<_, ApiError>(Json(json!(all)))
        })
        .await
}
