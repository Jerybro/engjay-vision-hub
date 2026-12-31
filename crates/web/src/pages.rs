//! 網頁檔案直接包在執行檔裡，部署只要一個檔。

use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};

macro_rules! files {
    ($($name:literal)+) => { [$(($name, include_str!(concat!("../static/", $name)))),+] };
}

const FILES: [(&str, &str); 28] = files!(
    "app.css" "controls.css" "watch.css" "manage.css" "narrow.css" "app.js" "base.js" "forms.js" "charts.js" "live.js" "shapes.js" "login.js"
    "home.js" "wall.js" "events.js" "playback.js" "find.js" "map.js" "tasks.js" "task_form.js" "templates.js" "orders.js"
    "report.js" "datasets.js" "models.js" "notices.js" "places.js" "admin.js"
);

pub async fn home() -> Html<&'static str> {
    Html(include_str!("../static/index.html"))
}

pub async fn login() -> Html<&'static str> {
    Html(include_str!("../static/login.html"))
}

pub async fn file(Path(name): Path<String>) -> Response {
    let kind = if name.ends_with(".css") {
        "text/css; charset=utf-8"
    } else {
        "text/javascript; charset=utf-8"
    };
    match FILES.iter().find(|(n, _)| *n == name) {
        // no-cache：每次都問一下新舊，更新程式後不會看到舊畫面
        Some((_, text)) => (
            [(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-cache")],
            *text,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
