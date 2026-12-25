//! 網頁檔案直接包在執行檔裡，部署只要一個檔。

use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};

const FILES: [(&str, &str, &str); 7] = [
    ("app.css", "text/css; charset=utf-8", include_str!("../static/app.css")),
    (
        "app.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/app.js"),
    ),
    (
        "base.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/base.js"),
    ),
    (
        "events.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/events.js"),
    ),
    (
        "report.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/report.js"),
    ),
    (
        "system.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/system.js"),
    ),
    (
        "login.js",
        "text/javascript; charset=utf-8",
        include_str!("../static/login.js"),
    ),
];

pub async fn home() -> Html<&'static str> {
    Html(include_str!("../static/index.html"))
}

pub async fn login() -> Html<&'static str> {
    Html(include_str!("../static/login.html"))
}

pub async fn file(Path(name): Path<String>) -> Response {
    match FILES.iter().find(|(n, _, _)| *n == name) {
        // no-cache：每次都問一下新舊，更新程式後不會看到舊畫面
        Some((_, kind, text)) => (
            [(header::CONTENT_TYPE, *kind), (header::CACHE_CONTROL, "no-cache")],
            *text,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
