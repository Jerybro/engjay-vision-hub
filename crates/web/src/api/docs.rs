//! 設定類資料的讀寫。共用的流程在這裡；每一種自己的規矩寫在 `Rules`。

use std::path::PathBuf;

use axum::Json;
use axum::body::Bytes;
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::response::Response;
use model::{Camera, Channel, Clip, Dataset, Doc, DocKind, Order, OrderNote, Site, Task, Trained, User};
use serde::Deserialize;
use serde_json::{Value, json};
use store::Store;

use super::media::may_play;
use super::{Reply, Shared, Who, picture, secrets, upright};
use crate::error::ApiError;
use crate::{App, now};

/// 一種設定自己的規矩。
trait Rules: Doc {
    /// 屬於哪個地點；Err 代表不分地點、大家都看得到
    fn site(&self, store: &Store) -> store::Result<Result<Option<i64>, Everyone>>;
    /// 給畫面看之前，藏起不該看的
    fn hide(self) -> Self {
        self
    }
    /// 存之前：補上畫面改不了的部分、檢查關聯的東西在不在。old 是 None 代表新增。
    fn prepare(&mut self, store: &Store, user: &User, old: Option<&Self>) -> Reply<()>;
    fn removable(_store: &Store, _id: i64) -> Reply<()> {
        Ok(())
    }
    /// 只屬於這一筆、要跟著刪掉的檔案。
    fn file(&self, _store: &Store) -> Option<PathBuf> {
        None
    }
}

struct Everyone;

fn camera_site(store: &Store, camera: i64) -> store::Result<Option<i64>> {
    match store.doc::<Camera>(camera) {
        Ok(c) => Ok(Some(c.body.site)),
        Err(store::Error::NoDoc(_)) => Ok(None), // 攝影機刪掉了，只剩看得到全部的人能看
        Err(other) => Err(other),
    }
}

impl Rules for Site {
    fn site(&self, _store: &Store) -> store::Result<Result<Option<i64>, Everyone>> {
        Ok(Err(Everyone)) // 地點本身另外用編號判斷
    }
    fn prepare(&mut self, _store: &Store, _user: &User, old: Option<&Self>) -> Reply<()> {
        self.plan = old.and_then(|o| o.plan.clone()); // 平面圖只能用上傳的
        Ok(())
    }
    fn removable(store: &Store, id: i64) -> Reply<()> {
        if store.docs::<Camera>()?.iter().any(|c| c.body.site == id) {
            return Err(ApiError::bad("這個地點還有攝影機，請先移到別的地點或刪除"));
        }
        // 刪掉的話，只能看這個地點的人會變成看得到全部
        if store.users()?.iter().any(|u| u.sites.contains(&id)) {
            return Err(ApiError::bad("還有帳號的權限綁在這個地點，請先調整"));
        }
        if store.docs::<Dataset>()?.iter().any(|d| d.body.site == Some(id)) {
            return Err(ApiError::bad("還有資料集屬於這個地點，請先調整"));
        }
        Ok(())
    }
}

impl Rules for Camera {
    fn site(&self, _store: &Store) -> store::Result<Result<Option<i64>, Everyone>> {
        Ok(Ok(Some(self.site)))
    }
    fn hide(self) -> Self {
        secrets::hide_camera(self)
    }
    fn prepare(&mut self, store: &Store, user: &User, old: Option<&Self>) -> Reply<()> {
        store.doc::<Site>(self.site)?;
        secrets::keep_camera(self, old).map_err(ApiError::bad)?;
        may_play(store, user, &self.url)?;
        // 裝置的通道對到哪台攝影機，決定警報歸誰看
        let port = |c: &Self| c.device.map(|d| (d, c.channel.clone()));
        if port(self).is_some() && port(self) != old.and_then(port) {
            if !user.everywhere() {
                return Err(ApiError::bad("對應的裝置要由看得到全部地點的管理者設定"));
            }
            if store.docs::<Self>()?.iter().any(|c| port(&c.body) == port(self)) {
                return Err(ApiError::bad("這個裝置通道已經對應到別台攝影機"));
            }
        }
        if self
            .device
            .is_some_and(|d| !store.devices().is_ok_and(|all| all.iter().any(|x| x.id == d)))
        {
            return Err(ApiError::missing("這台裝置"));
        }
        Ok(())
    }
    fn removable(store: &Store, id: i64) -> Reply<()> {
        if store.docs::<Task>()?.iter().any(|t| t.body.camera == id) {
            return Err(ApiError::bad("這台攝影機還有 AI 任務，請先刪除任務"));
        }
        Ok(())
    }
}

impl Rules for Task {
    fn site(&self, store: &Store) -> store::Result<Result<Option<i64>, Everyone>> {
        camera_site(store, self.camera).map(Ok)
    }
    fn prepare(&mut self, store: &Store, _user: &User, _old: Option<&Self>) -> Reply<()> {
        store.doc::<Camera>(self.camera)?;
        Ok(())
    }
}

impl Rules for Channel {
    fn site(&self, _store: &Store) -> store::Result<Result<Option<i64>, Everyone>> {
        Ok(Err(Everyone))
    }
    fn hide(self) -> Self {
        secrets::hide_channel(self)
    }
    fn prepare(&mut self, _store: &Store, _user: &User, old: Option<&Self>) -> Reply<()> {
        secrets::keep_channel(self, old).map_err(ApiError::bad)
    }
}

impl Rules for Order {
    fn site(&self, _store: &Store) -> store::Result<Result<Option<i64>, Everyone>> {
        Ok(Ok(self.site))
    }
    fn prepare(&mut self, store: &Store, user: &User, old: Option<&Self>) -> Reply<()> {
        // 留言和它屬於哪筆警報，建立之後就不能從這裡改
        self.notes = old.map(|o| o.notes.clone()).unwrap_or_default();
        if let Some(old) = old {
            self.event = old.event;
            if old.event.is_some() {
                self.site = old.site; // 地點跟著警報走
            }
        } else if let Some(event) = self.event {
            let event = super::events::visible(store, user, event)?;
            self.site = event.camera.map_or(Ok(None), |c| camera_site(store, c))?;
        }
        Ok(())
    }
}

impl Rules for Dataset {
    fn site(&self, _store: &Store) -> store::Result<Result<Option<i64>, Everyone>> {
        Ok(Ok(self.site))
    }
    fn prepare(&mut self, store: &Store, user: &User, old: Option<&Self>) -> Reply<()> {
        match self.site {
            Some(site) => drop(store.doc::<Site>(site)?),
            None if !user.everywhere() => return Err(ApiError::bad("請選資料集屬於哪個地點")),
            None => {}
        }
        // 已經標好的框記的是類別名稱，拿掉或改名就對不起來
        if old.is_some_and(|o| o.classes.iter().any(|c| !self.classes.contains(c))) {
            return Err(ApiError::bad("類別只能增加，不能刪除或改名"));
        }
        Ok(())
    }
    fn removable(store: &Store, id: i64) -> Reply<()> {
        if store.sample_counts(id)?.is_empty() {
            Ok(())
        } else {
            Err(ApiError::bad("資料集裡還有影像，請先清空"))
        }
    }
}

impl Rules for Trained {
    fn site(&self, _store: &Store) -> store::Result<Result<Option<i64>, Everyone>> {
        Ok(Err(Everyone))
    }
    fn prepare(&mut self, _store: &Store, _user: &User, old: Option<&Self>) -> Reply<()> {
        let old = old.ok_or_else(|| ApiError::bad("模型要用上傳的"))?;
        (self.file, self.classes, self.score) = (old.file.clone(), old.classes.clone(), old.score.clone());
        Ok(())
    }
    fn file(&self, store: &Store) -> Option<PathBuf> {
        Some(store.folder().join("models").join(&self.file))
    }
}

impl Rules for Clip {
    fn site(&self, store: &Store) -> store::Result<Result<Option<i64>, Everyone>> {
        camera_site(store, self.camera).map(Ok)
    }
    fn prepare(&mut self, _store: &Store, _user: &User, old: Option<&Self>) -> Reply<()> {
        let old = old.ok_or_else(|| ApiError::bad("片段要從回放剪出來"))?;
        *self = Self {
            name: std::mem::take(&mut self.name),
            ..old.clone()
        };
        Ok(())
    }
    fn file(&self, store: &Store) -> Option<PathBuf> {
        Some(store.folder().join("clips").join(&self.file))
    }
}

fn sees<T: Rules>(store: &Store, user: &User, id: i64, body: &T) -> store::Result<bool> {
    if T::KIND == DocKind::Site {
        return Ok(user.sees(Some(id)));
    }
    Ok(match body.site(store)? {
        Err(Everyone) => true,
        Ok(site) => user.sees(site),
    })
}

fn hidden<T: Rules>() -> ApiError {
    ApiError::missing(T::KIND.label())
}

fn all<T: Rules>(store: &Store, user: &User) -> Reply<Value> {
    let mut shown = Vec::new();
    for mut doc in store.docs::<T>()? {
        if sees(store, user, doc.id, &doc.body)? {
            doc.body = doc.body.hide();
            shown.push(serde_json::to_value(doc)?);
        }
    }
    Ok(Value::Array(shown))
}

fn create<T: Rules>(store: &Store, user: &User, body: Value) -> Reply<Value> {
    let mut body: T = serde_json::from_value(body)?;
    body.prepare(store, user, None)?;
    // 新地點還沒有編號，只有看得到全部的人能加
    if !sees(store, user, 0, &body)? {
        return Err(ApiError::not_allowed());
    }
    let id = store.add_doc(&body, now())?;
    after(store, id, &body)?;
    store.note(
        &user.name,
        &format!("新增{}", T::KIND.label()),
        &title(id, &body),
        now(),
    )?;
    Ok(json!({"id": id}))
}

fn change<T: Rules>(store: &Store, user: &User, id: i64, version: i64, body: Value) -> Reply<Value> {
    let old = store.doc::<T>(id)?.body;
    if !sees(store, user, id, &old)? {
        return Err(hidden::<T>());
    }
    let mut body: T = serde_json::from_value(body)?;
    body.prepare(store, user, Some(&old))?;
    if !sees(store, user, id, &body)? {
        return Err(ApiError::not_allowed()); // 不能把東西搬到自己管不到的地點
    }
    store.save_doc(id, version, &body, now())?;
    after(store, id, &body)?;
    store.note(
        &user.name,
        &format!("修改{}", T::KIND.label()),
        &title(id, &body),
        now(),
    )?;
    Ok(json!({"id": id}))
}

fn delete<T: Rules>(store: &Store, user: &User, id: i64) -> Reply<Value> {
    let old = store.doc::<T>(id)?.body;
    if !sees(store, user, id, &old)? {
        return Err(hidden::<T>());
    }
    T::removable(store, id)?;
    if let Some(Err(e)) = old.file(store).map(std::fs::remove_file)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(ApiError::bad("檔案正在使用，現在刪不掉，請稍後再試"));
    }
    store.remove_doc::<T>(id)?;
    store.note(&user.name, &format!("刪除{}", T::KIND.label()), &title(id, &old), now())?;
    Ok(json!({"ok": true}))
}

fn title<T: Doc>(id: i64, body: &T) -> String {
    if body.name().is_empty() {
        format!("編號 {id}")
    } else {
        body.name().to_owned()
    }
}

/// 看得到的資料集；裡面是現場影像，所以照地點分。
pub fn dataset(store: &Store, user: &User, id: i64) -> Reply<Dataset> {
    let found = store.doc::<Dataset>(id)?.body;
    if sees(store, user, id, &found)? {
        Ok(found)
    } else {
        Err(hidden::<Dataset>())
    }
}

/// 存好之後要連帶做的事。
fn after<T: Rules>(store: &Store, id: i64, body: &T) -> Reply<()> {
    let body = serde_json::to_value(body)?;
    match T::KIND {
        DocKind::Camera => {
            let camera: Camera = serde_json::from_value(body)?;
            if let Some(device) = camera.device {
                store.adopt_events(id, device, &camera.channel)?;
            }
        }
        DocKind::Model => {
            let active = serde_json::from_value::<Trained>(body)?.active;
            let others = store
                .docs::<Trained>()?
                .into_iter()
                .filter(|m| active && m.id != id && m.body.active);
            for other in others {
                // 同時只用一個模型
                store.change_doc::<Trained>(other.id, now(), |m| {
                    m.active = false;
                    Ok(())
                })?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// 依種類叫對的型別；加一種設定時，這裡沒加會編譯不過。
macro_rules! by_kind {
    ($kind:expr, $work:ident($($argument:expr),*)) => {
        match $kind {
            DocKind::Site => $work::<Site>($($argument),*),
            DocKind::Camera => $work::<Camera>($($argument),*),
            DocKind::Task => $work::<Task>($($argument),*),
            DocKind::Channel => $work::<Channel>($($argument),*),
            DocKind::Order => $work::<Order>($($argument),*),
            DocKind::Dataset => $work::<Dataset>($($argument),*),
            DocKind::Model => $work::<Trained>($($argument),*),
            DocKind::Clip => $work::<Clip>($($argument),*),
        }
    };
}

fn kind(name: &str, user: &User, writing: bool) -> Reply<DocKind> {
    let kind = DocKind::from_code(name).ok_or_else(|| ApiError::missing("這種資料"))?;
    let least = if writing { kind.writer() } else { kind.reader() };
    if user.role >= least {
        Ok(kind)
    } else {
        Err(ApiError::not_allowed())
    }
}

pub async fn list(State(app): Shared, Who(user): Who, Path(name): Path<String>) -> Reply {
    let kind = kind(&name, &user, false)?;
    app.gate.run(move |s| by_kind!(kind, all(s, &user))).await.map(Json)
}

pub async fn add(
    State(app): Shared,
    Who(user): Who,
    Path(name): Path<String>,
    body: Result<Json<Value>, JsonRejection>,
) -> Reply {
    let (kind, Json(body)) = (kind(&name, &user, true)?, body?);
    app.gate
        .run(move |s| by_kind!(kind, create(s, &user, body)))
        .await
        .map(Json)
}

#[derive(Deserialize)]
pub struct Change {
    version: i64,
    body: Value,
}

pub async fn save(
    State(app): Shared,
    Who(user): Who,
    Path((name, id)): Path<(String, i64)>,
    body: Result<Json<Change>, JsonRejection>,
) -> Reply {
    let (kind, Json(Change { version, body })) = (kind(&name, &user, true)?, body?);
    app.gate
        .run(move |s| by_kind!(kind, change(s, &user, id, version, body)))
        .await
        .map(Json)
}

pub async fn remove(State(app): Shared, Who(user): Who, Path((name, id)): Path<(String, i64)>) -> Reply {
    let kind = kind(&name, &user, true)?;
    app.gate
        .run(move |s| by_kind!(kind, delete(s, &user, id)))
        .await
        .map(Json)
}

#[derive(Deserialize)]
pub struct Note {
    text: String,
}

pub async fn order_note(
    State(app): Shared,
    Who(user): Who,
    Path(id): Path<i64>,
    body: Result<Json<Note>, JsonRejection>,
) -> Reply {
    let Json(Note { text }) = body?;
    app.gate
        .run(move |s| {
            if !sees(s, &user, id, &s.doc::<Order>(id)?.body)? {
                return Err(hidden::<Order>());
            }
            let note = OrderNote {
                at: now(),
                who: user.name.clone(),
                text: text.trim().to_owned(),
            };
            s.change_doc::<Order>(id, now(), |o| {
                o.notes.push(note.clone());
                Ok(())
            })?;
            Ok(Json(json!({"ok": true})))
        })
        .await
}

pub async fn plan(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply<Response> {
    app.gate
        .run(move |s| {
            let site = s.doc::<Site>(id)?.body;
            if !user.sees(Some(id)) {
                return Err(hidden::<Site>());
            }
            picture(s.image_file(&site.plan.ok_or_else(|| ApiError::missing("平面圖"))?))
        })
        .await
}

pub async fn upload_plan(State(app): Shared, Who(user): Who, Path(id): Path<i64>, data: Bytes) -> Reply {
    save_plan(&app, user, id, data).await
}

async fn save_plan(app: &App, user: User, id: i64, data: Bytes) -> Reply {
    app.gate
        .run(move |s| {
            let (data, _) = upright(&data)?;
            let name = s.save_image(&data)?;
            s.change_doc::<Site>(id, now(), |site| {
                site.plan = Some(name.clone());
                Ok(())
            })?;
            s.note(&user.name, "上傳平面圖", &format!("地點 {id}"), now())?;
            Ok::<_, ApiError>(Json(json!({"ok": true})))
        })
        .await
}
