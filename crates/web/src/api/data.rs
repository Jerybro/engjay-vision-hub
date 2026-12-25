//! 資料集、標註、模型、訓練。

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::{Body, Bytes};
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, Request, State};
use axum::response::Response;
use dataset::Import;
use detect::Detector;
use engine::Eyes;
use model::{Dataset, Trained, User};
use serde::Deserialize;
use serde_json::json;
use store::{Label, NewSample, Sample, Store, Wanted};

use super::docs::dataset;
use super::{Reply, Shared, Who, camera, file, picture, receive, upright};
use crate::error::ApiError;
use crate::now;

const PAGE: usize = 60;
const IMPORT: u64 = 4 * 1024 * 1024 * 1024;
const KEEP_EXPORTS: Duration = Duration::from_secs(3600);
const MODEL: u64 = 1024 * 1024 * 1024;

#[derive(Deserialize)]
pub struct Page {
    #[serde(default)]
    state: String,
    #[serde(default)]
    class: String,
    #[serde(default)]
    unclear: bool,
    #[serde(default)]
    after: i64,
}

pub async fn samples(
    State(app): Shared,
    Who(user): Who,
    Path(id): Path<i64>,
    asked: Result<Query<Page>, QueryRejection>,
) -> Reply {
    let Query(Page {
        state,
        class,
        unclear,
        after,
    }) = asked?;
    let wanted = Wanted { state, class, unclear };
    app.gate
        .run(move |s| {
            dataset(s, &user, id)?;
            let mut items = s.samples(id, &wanted, after, PAGE + 1)?;
            let more = items.len() > PAGE;
            items.truncate(PAGE);
            let next = items.last().filter(|_| more).map(|i| i.id);
            let counts: serde_json::Map<_, _> = s.sample_counts(id)?.into_iter().map(|(k, n)| (k, n.into())).collect();
            Ok::<_, ApiError>(Json(json!({"items": items, "next": next, "counts": counts})))
        })
        .await
}

/// 看得到的那張影像。
fn mine(store: &Store, user: &User, id: i64) -> Reply<(Sample, Dataset)> {
    let sample = store.sample(id)?;
    let about = dataset(store, user, sample.dataset)?;
    Ok((sample, about))
}

fn add(store: &Store, user: &User, set: i64, camera: Option<i64>, data: &[u8]) -> Reply {
    let about = dataset(store, user, set)?;
    // 收進別的地點的資料集，等於給那邊的人看
    if let (Some(site), Some(from)) = (about.site, camera)
        && super::camera(store, user, from)?.site != site
    {
        return Err(ApiError::bad("這台攝影機和資料集不是同一個地點"));
    }
    let new = put_in(store, user, set, data, &[])?;
    Ok(Json(json!({"new": new})))
}

fn put_in(store: &Store, user: &User, set: i64, data: &[u8], boxes: &[Label]) -> Reply<bool> {
    let (data, size) = upright(data)?;
    let picture = image::load_from_memory(&data).map_err(detect::Error::from)?;
    let new = NewSample {
        data: &data,
        size,
        quality: detect::quality::judge(&picture).unwrap_or_default(),
        boxes,
    };
    Ok(store.add_sample(set, &new, &user.name, now())?)
}

/// 匯入別處標好的 YOLO 或 COCO 壓縮檔；有框的直接等審核。
pub async fn import(State(app): Shared, Who(user): Who, Path(id): Path<i64>, body: Body) -> Reply {
    let name = format!("import-{}.zip", store::random_hex::<6>()?);
    let who = user.clone();
    let target = app
        .gate
        .run(move |s| {
            dataset(s, &who, id)?; // 先確定能用，才肯收大檔
            let folder = s.folder().join("exports");
            std::fs::create_dir_all(&folder)?;
            Ok::<_, ApiError>(folder.join(name))
        })
        .await?;
    receive(body, target.clone(), IMPORT).await?;
    app.gate
        .run(move |s| {
            let done = unpack(s, &user, id, &target);
            std::fs::remove_file(&target)?;
            done
        })
        .await
}

fn unpack(store: &Store, user: &User, id: i64, file: &std::path::Path) -> Reply {
    let about = dataset(store, user, id)?;
    let import = Import::open(std::fs::File::open(file)?)?;
    let unknown: Vec<&str> = import
        .classes
        .iter()
        .filter(|c| !about.classes.contains(c))
        .map(String::as_str)
        .collect();
    if !unknown.is_empty() {
        let names = unknown.join("、");
        return Err(ApiError::bad(format!("資料集還沒有這些類別，請先加上：{names}")));
    }
    let (mut added, mut same, mut failed) = (0, 0, Vec::new());
    import.each(|name, data, boxes| {
        match put_in(store, user, id, data, &boxes) {
            Ok(true) => added += 1,
            Ok(false) => same += 1,
            Err(problem) => failed.push(format!("{name}：{}", problem.message)),
        }
        Ok::<_, ApiError>(())
    })?;
    store.note(&user.name, "匯入標註", &format!("{}：{added} 張", about.name), now())?;
    let some: Vec<&String> = failed.iter().take(5).collect();
    Ok(Json(
        json!({"added": added, "same": same, "failed": failed.len(), "problems": some}),
    ))
}

pub async fn upload(State(app): Shared, Who(user): Who, Path(id): Path<i64>, data: Bytes) -> Reply {
    app.gate.run(move |s| add(s, &user, id, None, &data)).await
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum From {
    Event(i64),
    Camera(i64),
}

/// 把警報影像，或攝影機現在的畫面，放進資料集。
pub async fn take(
    State(app): Shared,
    Who(user): Who,
    Path(id): Path<i64>,
    body: Result<Json<From>, JsonRejection>,
) -> Reply {
    let Json(from) = body?;
    let frame = if let From::Camera(c) = from {
        app.engine.latest(c)
    } else {
        None
    };
    app.gate
        .run(move |s| match from {
            From::Event(event) => {
                let from = super::events::visible(s, &user, event)?.camera;
                add(s, &user, id, from, &std::fs::read(s.image_path(event)?)?)
            }
            From::Camera(c) => {
                camera(s, &user, c)?;
                add(
                    s,
                    &user,
                    id,
                    Some(c),
                    &frame.ok_or_else(|| ApiError::missing("目前的畫面"))?.jpeg,
                )
            }
        })
        .await
}

pub async fn image(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply<Response> {
    app.gate
        .run(move |s| picture(s.image_file(&mine(s, &user, id)?.0.image)))
        .await
}

#[derive(Deserialize)]
pub struct Labeling {
    expected: String,
    /// labeled 送審、approved 通過、rejected 退回
    state: String,
    boxes: Vec<Label>,
}

fn fits(sample: &Sample, about: &Dataset, boxes: &[Label]) -> Reply<()> {
    let inside = |v: f64| (0.0..=1.0).contains(&v);
    let good = |b: &Label| {
        let a = b.area;
        about.classes.contains(&b.class)
            && [a.x, a.y, a.x + a.w - 1e-9, a.y + a.h - 1e-9]
                .iter()
                .all(|v| inside(*v))
            && a.w > 0.0
            && a.h > 0.0
    };
    if boxes.len() <= 500 && boxes.iter().all(good) {
        Ok(())
    } else {
        Err(ApiError::bad(format!(
            "影像 {} 有框超出畫面，或類別不在資料集裡",
            sample.id
        )))
    }
}

/// 標的人和審的人要不同人；系統管理者例外，不然一個人用不了。
pub async fn label(
    State(app): Shared,
    Who(user): Who,
    Path(id): Path<i64>,
    body: Result<Json<Labeling>, JsonRejection>,
) -> Reply {
    let Json(asked) = body?;
    app.gate
        .run(move |s| {
            let (sample, about) = mine(s, &user, id)?;
            fits(&sample, &about, &asked.boxes)?;
            let state = match asked.state.as_str() {
                "labeled" => "labeled",
                review @ ("approved" | "rejected") => {
                    if user.role < model::Role::Manager {
                        return Err(ApiError::not_allowed());
                    }
                    if sample.state != "labeled" || asked.boxes != sample.boxes {
                        return Err(ApiError::bad("只能審核已經送審、而且內容沒再改過的"));
                    }
                    if sample.who == user.name && user.role != model::Role::Admin {
                        return Err(ApiError::bad("自己標的要請別人審"));
                    }
                    if review == "approved" { "approved" } else { "rejected" }
                }
                _ => return Err(ApiError::bad("狀態不對")),
            };
            s.label_sample(id, &asked.expected, state, &asked.boxes, &user.name, now())?;
            Ok::<_, ApiError>(Json(json!({"ok": true})))
        })
        .await
}

pub async fn remove(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply {
    app.gate
        .run(move |s| {
            mine(s, &user, id)?;
            Ok::<_, ApiError>(s.remove_sample(id)?)
        })
        .await?;
    Ok(Json(json!({"ok": true})))
}

/// 用目前的模型先框一次，人再改；只回傳建議，不存檔。
pub async fn guess(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply {
    let Eyes::Ready { detector, .. } = app.engine.eyes() else {
        return Err(ApiError::bad("還沒有可以用的偵測模型"));
    };
    app.gate
        .run(move |s| {
            let (sample, Dataset { classes, .. }) = mine(s, &user, id)?;
            let picture = image::open(s.image_file(&sample.image)).map_err(detect::Error::from)?;
            let found = detector
                .find(&picture, 0.35)?
                .into_iter()
                .filter(|f| classes.contains(&f.label));
            let boxes: Vec<Label> = found
                .map(|f| Label {
                    class: f.label,
                    area: f.area,
                })
                .collect();
            Ok::<_, ApiError>(Json(json!({"boxes": boxes})))
        })
        .await
}

/// 匯出檔一小時後就清掉；還在下載的已經打開了，不受影響。
fn drop_old(folder: &std::path::Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let age = entry.metadata()?.modified()?.elapsed().unwrap_or_default();
        if age > KEEP_EXPORTS {
            std::fs::remove_file(entry.path()).ok(); // Windows 上還有人在讀就刪不掉，下次再刪
        }
    }
    Ok(())
}

pub async fn export(State(app): Shared, Who(user): Who, Path(id): Path<i64>, request: Request) -> Reply<Response> {
    let path = app
        .gate
        .run(move |s| {
            let about = dataset(s, &user, id)?;
            let folder = s.folder().join("exports");
            std::fs::create_dir_all(&folder)?;
            drop_old(&folder)?;
            // 每次各寫各的，別人正在下載的那份不會被蓋掉
            let path = folder.join(format!("dataset-{id}-{}.zip", store::random_hex::<6>()?));
            dataset::zipped(s, id, &about, &path)?;
            Ok::<_, ApiError>(path)
        })
        .await?;
    file(path, request, Some(format!("dataset-{id}.zip"))).await
}

// ---- 模型 ----

#[derive(Deserialize)]
pub struct About {
    name: String,
    #[serde(default)]
    note: String,
    /// 用逗號分開，順序要和訓練時一樣
    classes: String,
}

/// 上傳 ONNX 模型。先真的跑一次，看得懂輸出才收。
pub async fn upload_model(
    State(app): Shared,
    Who(user): Who,
    asked: Result<Query<About>, QueryRejection>,
    body: Body,
) -> Reply {
    let Query(About { name, note, classes }) = asked?;
    let classes = classes
        .split([',', '，', '\n'])
        .map(|c| c.trim().to_owned())
        .filter(|c| !c.is_empty())
        .collect();
    let file = format!("{}.onnx", store::random_hex::<8>()?);
    let trained = Trained {
        name,
        note,
        file: file.clone(),
        classes,
        active: false,
        score: None,
    };
    model::Doc::check(&trained).map_err(ApiError::bad)?;
    let path = app.settings.data().join("models").join(&file);
    receive(body, path.clone(), MODEL).await?;
    app.gate
        .run(move |s| {
            let kept = Detector::open(&path, &trained.classes)
                .map_err(ApiError::from)
                .and_then(|d| Ok((s.add_doc(&trained, now())?, d.device)));
            if kept.is_err() {
                std::fs::remove_file(&path)?; // 用不了的不留
            }
            let (id, device) = kept?;
            s.note(&user.name, "上傳模型", &trained.name, now())?;
            Ok::<_, ApiError>(Json(json!({"id": id, "device": device})))
        })
        .await
}

#[derive(Deserialize)]
pub struct On {
    dataset: i64,
}

pub async fn measure(
    State(app): Shared,
    Who(user): Who,
    Path(id): Path<i64>,
    body: Result<Json<On>, JsonRejection>,
) -> Reply {
    let Json(On { dataset: set }) = body?;
    app.gate
        .run(move |s| {
            let about = s.doc::<Trained>(id)?.body;
            let on = dataset(s, &user, set)?.name;
            let detector = Detector::open(&s.folder().join("models").join(&about.file), &about.classes)?;
            let score = json!({"dataset": on, "at": now(), "result": dataset::measure(s, set, &detector)?});
            s.change_doc::<Trained>(id, now(), |m| {
                m.score = Some(score.clone());
                Ok(())
            })?;
            Ok::<_, ApiError>(Json(score))
        })
        .await
}

#[derive(Deserialize)]
pub struct Train {
    dataset: i64,
    name: String,
}

pub async fn train(State(app): Shared, Who(user): Who, body: Result<Json<Train>, JsonRejection>) -> Reply {
    let Json(Train { dataset: set, name }) = body?;
    if !app.trainer.ready() {
        return Err(ApiError::bad("還沒設定訓練程式，做法見 README"));
    }
    let same = Arc::clone(&app);
    app.gate
        .run_shared(move |s| {
            let about = dataset(s, &user, set)?;
            let trial = Trained {
                name: name.clone(),
                note: String::new(),
                file: String::new(),
                classes: about.classes.clone(),
                active: false,
                score: None,
            };
            model::Doc::check(&trial).map_err(ApiError::bad)?;
            if s.docs::<Trained>()?.iter().any(|m| m.body.name == name) {
                return Err(ApiError::bad("已經有同名的模型"));
            }
            s.note(&user.name, "開始訓練", &name, now())?;
            same.trainer.start(Arc::clone(s), set, about, name, now())?;
            Ok::<_, ApiError>(Json(json!({"ok": true})))
        })
        .await
}

pub async fn training(State(app): Shared, Who(_): Who) -> Reply {
    Ok(Json(
        json!({"ready": app.trainer.ready(), "state": app.trainer.state()}),
    ))
}
