//! 有新警報就馬上推給接著的程式（SSE）；斷線重接時帶著上次的編號，中間的不會漏。

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderMap, Method, header};
use axum::response::{IntoResponse, Response};
use store::Filter;
use tokio_stream::wrappers::ReceiverStream;

use super::events::show;
use super::{Reply, Shared, allowed};
use crate::App;
use crate::access::identify;
use crate::error::ApiError;

const EACH: Duration = Duration::from_secs(1);
/// 沒有新警報時也送一行註解，讓中間的設備不會當成斷線
const ALIVE: Duration = Duration::from_secs(15);
const AT_ONCE: usize = 200;

/// 上次之後的新警報，照編號由小到大。每次都重新認身分，停用的帳號馬上收不到。
async fn fresh(app: &App, headers: &HeaderMap, last: i64) -> Reply<(String, i64)> {
    let loopback = app.settings.loopback();
    let user = identify(&app.gate, &Method::GET, headers, loopback)
        .await?
        .ok_or_else(ApiError::not_allowed)?;
    app.gate
        .run(move |s| {
            let filter = Filter {
                cameras: allowed(s, &user)?,
                after_id: Some(last),
                ..Filter::default()
            };
            let (mut text, mut last) = (String::new(), last);
            for event in s.next_events(&filter, AT_ONCE)? {
                last = event.id;
                let shown = serde_json::to_string(&show(event, Vec::new()))?;
                text.push_str(&format!("id: {last}\nevent: alarm\ndata: {shown}\n\n"));
            }
            Ok::<_, ApiError>((text, last))
        })
        .await
}

pub async fn stream(State(app): Shared, headers: HeaderMap) -> Reply<Response> {
    let resumed = headers.get("last-event-id").and_then(|v| v.to_str().ok()?.parse().ok());
    let mut last: i64 = match resumed {
        Some(id) => id,
        None => app
            .gate
            .run(|s| s.newest(&Filter::default()))
            .await?
            .map_or(0, |e| e.id),
    };
    let (send, receive) = tokio::sync::mpsc::channel::<Result<Bytes, std::convert::Infallible>>(2);
    let app = Arc::clone(&app);
    tokio::spawn(async move {
        let mut said = Instant::now();
        let mut text = ": 已接上\n\n".to_owned();
        while !send.is_closed() {
            if !text.is_empty() {
                said = Instant::now();
                if send.send(Ok(std::mem::take(&mut text).into())).await.is_err() {
                    return;
                }
            }
            tokio::time::sleep(EACH).await;
            // 認不出身分或讀不到資料就結束，讓對方重接，不會默默停著
            let Ok((new, at)) = fresh(&app, &headers, last).await else {
                return;
            };
            (text, last) = (new, at);
            if text.is_empty() && said.elapsed() > ALIVE {
                text = ":\n\n".to_owned();
            }
        }
    });
    Ok((
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        Body::from_stream(ReceiverStream::new(receive)),
    )
        .into_response())
}
