//! 全部的路徑。每一條都要寫最低需要什麼身分；沒寫的沒有辦法加進來。

mod ai;
mod data;
mod docs;
mod events;
mod media;
mod people;
mod push;
mod secrets;
mod system;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::{Next, from_fn};
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, post, put};
use image::codecs::jpeg::JpegEncoder;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageReader};
use model::Role::{Admin, Manager, Operator, Viewer};
use model::{Camera, Role, User};
use store::Store;
use tokio_stream::StreamExt;
use tower::ServiceExt;

use crate::error::ApiError;
use crate::{App, pages};

type Shared = State<Arc<App>>;
type Reply<T = axum::Json<serde_json::Value>> = Result<T, ApiError>;

const SMALL_BODY: usize = 256 * 1024;
const PICTURE: usize = 12 * 1024 * 1024;

/// 已經登入的人；身分由登記路徑時檢查過。
pub struct Who(pub User);

impl<S: Send + Sync> FromRequestParts<S> for Who {
    type Rejection = ApiError;
    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, ApiError> {
        let user = parts.extensions.get::<User>().cloned();
        user.map(Self)
            .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "need_login", "請先登入"))
    }
}

struct Paths(Router<Arc<App>>);

impl Paths {
    fn at(self, path: &str, least: Role, handler: MethodRouter<Arc<App>>) -> Self {
        let check = from_fn(move |Who(user): Who, request: Request, next: Next| async move {
            if user.role >= least {
                next.run(request).await
            } else {
                ApiError::not_allowed().into_response()
            }
        });
        Self(self.0.route(path, handler.route_layer(check)))
    }
}

pub fn routes(_app: &Arc<App>) -> Router<Arc<App>> {
    let open = Router::new()
        .route("/login", get(pages::login).post(people::login))
        .route("/static/{name}", get(pages::file))
        .route("/ingest/{token}", get(events::ingest_test).post(events::ingest));
    Paths(open)
        .at("/", Viewer, get(pages::home))
        .at("/api/me", Viewer, get(people::me))
        .at("/api/me/password", Viewer, post(people::my_password))
        .at("/api/logout", Viewer, post(people::logout))
        .at("/api/pulse", Viewer, get(events::pulse))
        .at("/api/events", Viewer, get(events::list))
        .at("/api/events/handle", Operator, post(events::handle_many))
        .at("/api/events/pack.zip", Viewer, get(events::pack))
        .at("/api/events/{id}", Viewer, get(events::one))
        .at("/api/events/{id}/image", Viewer, get(events::image))
        .at("/api/events/{id}/handle", Operator, post(events::handle))
        .at("/api/report", Viewer, get(events::report))
        .at("/api/report.csv", Viewer, get(events::report_csv))
        .at("/api/crossings", Viewer, get(events::crossings))
        .at("/api/docs/{kind}", Viewer, get(docs::list).post(docs::add))
        .at("/api/docs/{kind}/{id}", Viewer, put(docs::save).delete(docs::remove))
        .at("/api/orders/{id}/notes", Operator, post(docs::order_note))
        .at("/api/sites/{id}/plan", Viewer, get(docs::plan))
        .at(
            "/api/sites/{id}/plan/upload",
            Admin,
            post(docs::upload_plan).layer(DefaultBodyLimit::max(PICTURE)),
        )
        .at("/api/events/stream", Viewer, get(push::stream))
        .at("/api/live", Viewer, get(media::live))
        .at("/api/cameras/health", Viewer, get(media::health))
        .at("/api/cameras/{id}/frame", Viewer, get(media::frame))
        .at("/api/cameras/{id}/found", Viewer, get(media::found))
        .at("/api/cameras/test", Manager, post(media::test))
        .at("/api/recordings", Viewer, get(media::recordings))
        .at("/api/recordings/{id}/video", Viewer, get(media::recording))
        .at("/api/clips", Operator, post(media::clip))
        .at("/api/clips/{id}/video", Viewer, get(media::clip_video))
        .at("/api/videos", Manager, get(media::videos))
        .at(
            "/api/videos/{name}",
            Manager,
            post(media::upload_video).layer(DefaultBodyLimit::disable()),
        )
        .at("/api/scenes", Viewer, get(ai::scenes))
        .at("/api/scenes/{id}/image", Viewer, get(ai::scene_image))
        .at("/api/ask", Viewer, post(ai::ask))
        .at("/api/digest", Viewer, post(ai::digest))
        .at("/api/steps/test", Manager, post(ai::try_step))
        .at("/api/datasets/{id}/samples", Viewer, get(data::samples))
        .at(
            "/api/datasets/{id}/samples/upload",
            Manager,
            post(data::upload).layer(DefaultBodyLimit::max(PICTURE)),
        )
        .at(
            "/api/datasets/{id}/import",
            Manager,
            post(data::import).layer(DefaultBodyLimit::disable()),
        )
        .at("/api/datasets/{id}/samples/take", Operator, post(data::take))
        .at("/api/datasets/{id}/export.zip", Manager, get(data::export))
        .at("/api/samples/{id}", Operator, put(data::label))
        .at("/api/samples/{id}/remove", Manager, delete(data::remove))
        .at("/api/samples/{id}/image", Viewer, get(data::image))
        .at("/api/samples/{id}/guess", Operator, post(data::guess))
        .at(
            "/api/models",
            Admin,
            post(data::upload_model).layer(DefaultBodyLimit::disable()),
        )
        .at("/api/models/{id}/measure", Manager, post(data::measure))
        .at("/api/training", Manager, get(data::training).post(data::train))
        .at("/api/users", Admin, get(people::users).post(people::add_user))
        .at("/api/users/{id}", Admin, put(people::change_user))
        .at("/api/keys", Admin, get(people::keys).post(people::add_key))
        .at("/api/keys/{id}", Admin, delete(people::remove_key))
        .at("/api/audit", Admin, get(people::audit))
        .at("/api/system", Viewer, get(system::state))
        .at("/api/devices", Admin, post(system::add_device))
        .at("/api/verify/retry", Operator, post(system::retry))
        .at("/api/notices", Admin, get(system::notices))
        .at("/api/channels/{id}/test", Admin, post(system::test_channel))
        .0
        .layer(DefaultBodyLimit::max(SMALL_BODY))
}

/// 這個人看得到的攝影機。
fn cameras(store: &Store, user: &User) -> store::Result<BTreeMap<i64, Camera>> {
    let all = store.docs::<Camera>()?.into_iter();
    Ok(all
        .filter(|c| user.sees(Some(c.body.site)))
        .map(|c| (c.id, c.body))
        .collect())
}

fn camera(store: &Store, user: &User, id: i64) -> Reply<Camera> {
    cameras(store, user)?
        .remove(&id)
        .ok_or_else(|| ApiError::missing("這台攝影機"))
}

/// 查警報時要加的限制：看得到全部地點的人不限，其他人只看得到自己的攝影機。
fn allowed(store: &Store, user: &User) -> store::Result<Option<Vec<i64>>> {
    if user.everywhere() {
        Ok(None)
    } else {
        cameras(store, user).map(|c| Some(c.into_keys().collect()))
    }
}

/// 存在資料夾裡的圖。
fn picture(path: PathBuf) -> Reply<Response> {
    let kind = if path.extension().is_some_and(|x| x == "png") {
        "image/png"
    } else {
        "image/jpeg"
    };
    let data = std::fs::read(path)?;
    Ok((
        [
            (header::CONTENT_TYPE, kind),
            (header::CACHE_CONTROL, "private, max-age=86400"),
        ],
        data,
    )
        .into_response())
}

/// 影片或大檔：邊讀邊送，支援拖拉進度。
async fn file(path: PathBuf, request: Request, name: Option<String>) -> Reply<Response> {
    let served = tower_http::services::ServeFile::new(path).oneshot(request).await;
    let mut response = match served {
        Ok(response) => response.map(Body::new),
        Err(never) => match never {},
    };
    if response.status() == StatusCode::NOT_FOUND {
        return Err(ApiError::missing("這個檔案"));
    }
    if let Some(value) = name.and_then(|n| HeaderValue::from_str(&format!("attachment; filename=\"{n}\"")).ok()) {
        response.headers_mut().insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

/// 把上傳的內容寫進檔案；超過上限、斷線就刪掉不留半個檔。
async fn receive(body: Body, target: PathBuf, most: u64) -> Reply<()> {
    // 每次上傳各用各的暫存檔，同時傳同名的也不會混在一起
    let part = target.with_extension(format!("{}.part", store::random_hex::<6>()?));
    let done = match write_all(body, &part, most).await {
        Ok(()) => place(&part, &target).await,
        failed => failed,
    };
    if done.is_err() {
        tokio::fs::remove_file(&part).await?;
    }
    done
}

/// 先占住檔名再換上去；兩個人同時傳同名的，只有一個會成功。
async fn place(part: &std::path::Path, target: &std::path::Path) -> Reply<()> {
    match tokio::fs::File::create_new(target).await {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(ApiError::bad("已經有同名的檔案"));
        }
        other => drop(other?),
    }
    Ok(tokio::fs::rename(part, target).await?)
}

async fn write_all(body: Body, part: &std::path::Path, most: u64) -> Reply<()> {
    use tokio::io::AsyncWriteExt;
    let mut file = tokio::fs::File::create(part).await?;
    let mut stream = body.into_data_stream();
    let mut size = 0;
    while let Some(piece) = stream.next().await {
        let piece = piece.map_err(|e| ApiError::bad(format!("上傳中斷：{e}")))?;
        size += piece.len() as u64;
        if size > most {
            return Err(ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "too_big",
                format!("檔案超過 {} MB", most / 1024 / 1024),
            ));
        }
        file.write_all(&piece).await?;
    }
    Ok(file.flush().await?)
}

/// 轉正後的圖，和它的寬高。
type Upright<'a> = (Cow<'a, [u8]>, (u32, u32));

/// 上傳的圖要真的打得開，回傳（圖, 寬高）。手機照片常是躺著存、另外註明要轉幾度，這裡先轉正，後面才不會各看各的。
fn upright(data: &[u8]) -> Reply<Upright<'_>> {
    let unreadable = || ApiError::bad("這不是 JPEG 或 PNG 圖片");
    if !data.starts_with(b"\xff\xd8\xff") && !data.starts_with(b"\x89PNG") {
        return Err(unreadable());
    }
    let read = || {
        let mut decoder = ImageReader::new(Cursor::new(data))
            .with_guessed_format()?
            .into_decoder()?;
        let turn = decoder.orientation()?;
        let mut picture = DynamicImage::from_decoder(decoder)?;
        if turn == Orientation::NoTransforms {
            return Ok((Cow::Borrowed(data), (picture.width(), picture.height())));
        }
        picture.apply_orientation(turn);
        let mut turned = Vec::new();
        picture
            .to_rgb8()
            .write_with_encoder(JpegEncoder::new_with_quality(&mut turned, 95))?;
        Ok::<_, image::ImageError>((Cow::Owned(turned), (picture.width(), picture.height())))
    };
    read().map_err(|_broken| unreadable())
}
