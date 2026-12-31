//! 登入、帳號、程式金鑰、操作紀錄。

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use model::{Role, Site};
use serde::Deserialize;
use serde_json::json;
use store::Store;

use super::{Reply, Shared, Who};
use crate::access::{hash_password, session};
use crate::error::ApiError;
use crate::now;

#[derive(Deserialize)]
pub struct Login {
    name: String,
    password: String,
}

pub async fn login(State(app): Shared, body: Result<Json<Login>, JsonRejection>) -> Reply<Response> {
    let Json(Login { name, password }) = body?;
    let _turn = app.access.turn().await?;
    let same = std::sync::Arc::clone(&app);
    let cookie = app
        .gate
        .run(move |s| same.access.login(s, name.trim(), &password))
        .await?;
    Ok(([(header::SET_COOKIE, cookie)], Json(json!({"ok": true}))).into_response())
}

pub async fn logout(State(app): Shared, headers: HeaderMap) -> Reply {
    if let Some(token) = session(&headers) {
        app.gate.run(move |s| s.close_session(&token)).await?;
    }
    Ok(Json(json!({"ok": true})))
}

pub async fn me(State(app): Shared, Who(user): Who) -> Reply {
    let (zone, today) = app
        .gate
        .run(|s| Ok::<_, store::Error>((s.zone().name(), s.day_hour(now()).0)))
        .await?;
    let mut kinds: Vec<&str> = model::kinds::KINDS.iter().map(|k| k.name).collect();
    kinds.dedup();
    Ok(Json(
        json!({"user": user, "role_name": user.role.label(), "zone": zone, "today": today, "ai": app.brain.is_some(), "kinds": kinds}),
    ))
}

#[derive(Deserialize)]
pub struct NewPassword {
    old: String,
    new: String,
}

pub async fn my_password(State(app): Shared, Who(user): Who, body: Result<Json<NewPassword>, JsonRejection>) -> Reply {
    let Json(NewPassword { old, new }) = body?;
    if user.id <= 0 {
        return Err(ApiError::bad("目前不是用帳號登入，沒有密碼可以改"));
    }
    let _turn = app.access.turn().await?;
    let same = std::sync::Arc::clone(&app);
    app.gate
        .run(move |s| {
            same.access.confirm(s, &user, &old)?;
            s.set_password(user.id, &hash_password(&new)?)?;
            s.note(&user.name, "改自己的密碼", "", now())?;
            Ok::<_, ApiError>(Json(json!({"ok": true})))
        })
        .await
}

pub async fn users(State(app): Shared, Who(user): Who) -> Reply {
    everywhere(&user)?;
    app.gate.run(|s| Ok::<_, store::Error>(Json(json!(s.users()?)))).await
}

/// 帳號、金鑰、操作紀錄不分地點，只給看得到全部的管理者。
fn everywhere(user: &model::User) -> Reply<()> {
    if user.everywhere() {
        Ok(())
    } else {
        Err(ApiError::not_allowed())
    }
}

fn name(text: &str) -> Reply<String> {
    let text = text.trim();
    if (1..=40).contains(&text.chars().count()) && !text.chars().any(char::is_control) {
        Ok(text.to_owned())
    } else {
        Err(ApiError::bad("名稱要 1 到 40 個字"))
    }
}

/// 系統管理者一定看得到全部；綁的地點要真的存在。
fn check_sites(store: &Store, role: Role, sites: &[i64]) -> Reply<()> {
    if role == Role::Admin && !sites.is_empty() {
        return Err(ApiError::bad("系統管理者不能限制地點；要限制請用場區管理者"));
    }
    let known: Vec<i64> = store.docs::<Site>()?.into_iter().map(|s| s.id).collect();
    if sites.iter().all(|s| known.contains(s)) {
        Ok(())
    } else {
        Err(ApiError::missing("選的地點"))
    }
}

#[derive(Deserialize)]
pub struct NewUser {
    name: String,
    password: String,
    role: Role,
    #[serde(default)]
    sites: Vec<i64>,
}

pub async fn add_user(State(app): Shared, Who(user): Who, body: Result<Json<NewUser>, JsonRejection>) -> Reply {
    let Json(new) = body?;
    everywhere(&user)?;
    app.gate
        .run(move |s| {
            if s.users()?.is_empty() && new.role != Role::Admin {
                return Err(ApiError::bad("第一個帳號要是系統管理者，之後才能登入管理"));
            }
            let named = name(&new.name)?;
            check_sites(s, new.role, &new.sites)?;
            let id = s.add_user(&named, &hash_password(&new.password)?, new.role, &new.sites)?;
            s.note(
                &user.name,
                "新增帳號",
                &format!("{named}（{}）", new.role.label()),
                now(),
            )?;
            Ok::<_, ApiError>(Json(json!({"id": id})))
        })
        .await
}

#[derive(Deserialize)]
pub struct UserChange {
    role: Role,
    #[serde(default)]
    sites: Vec<i64>,
    active: bool,
    /// 空白代表不改
    #[serde(default)]
    password: String,
}

pub async fn change_user(
    State(app): Shared,
    Who(user): Who,
    Path(id): Path<i64>,
    body: Result<Json<UserChange>, JsonRejection>,
) -> Reply {
    let Json(new) = body?;
    everywhere(&user)?;
    app.gate
        .run(move |s| {
            check_sites(s, new.role, &new.sites)?;
            let password = if new.password.is_empty() {
                None
            } else {
                Some(hash_password(&new.password)?)
            };
            s.change_user(id, new.role, &new.sites, new.active, password.as_deref())?;
            s.note(
                &user.name,
                "修改帳號",
                &format!(
                    "編號 {id}（{}{}）",
                    new.role.label(),
                    if new.active { "" } else { "，停用" }
                ),
                now(),
            )?;
            Ok::<_, ApiError>(Json(json!({"ok": true})))
        })
        .await
}

pub async fn keys(State(app): Shared, Who(user): Who) -> Reply {
    everywhere(&user)?;
    app.gate.run(|s| Ok::<_, store::Error>(Json(json!(s.keys()?)))).await
}

#[derive(Deserialize)]
pub struct NewKey {
    name: String,
    role: Role,
}

pub async fn add_key(State(app): Shared, Who(user): Who, body: Result<Json<NewKey>, JsonRejection>) -> Reply {
    let Json(new) = body?;
    everywhere(&user)?;
    // 金鑰外洩時，不能拿來開帳號
    if new.role == Role::Admin {
        return Err(ApiError::new(
            StatusCode::BAD_REQUEST,
            "bad_input",
            "金鑰最高只能給場區管理者的權限",
        ));
    }
    app.gate
        .run(move |s| {
            let named = name(&new.name)?;
            let token = s.add_key(&named, new.role, now())?;
            s.note(&user.name, "新增金鑰", &named, now())?;
            Ok::<_, ApiError>(Json(json!({"key": token})))
        })
        .await
}

pub async fn remove_key(State(app): Shared, Who(user): Who, Path(id): Path<i64>) -> Reply {
    everywhere(&user)?;
    app.gate
        .run(move |s| {
            s.remove_key(id)?;
            s.note(&user.name, "刪除金鑰", &format!("編號 {id}"), now())?;
            Ok::<_, store::Error>(Json(json!({"ok": true})))
        })
        .await
}

#[derive(Deserialize)]
pub struct Before {
    before: Option<i64>,
}

pub async fn audit(State(app): Shared, Who(user): Who, asked: Result<Query<Before>, QueryRejection>) -> Reply {
    let Query(Before { before }) = asked?;
    everywhere(&user)?;
    app.gate
        .run(move |s| Ok::<_, store::Error>(Json(json!(s.audit(before, 100)?))))
        .await
}
