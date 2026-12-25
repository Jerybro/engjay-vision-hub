//! 決定每筆警報要通知誰，然後送出去。

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

use chrono::{Datelike, Timelike};
use model::{Camera, Channel, Event, Verdict, kinds};
use notify::Message;
use serde_json::json;
use store::Saved;

use crate::{Engine, lock, now};

/// 正在送的通知，和各自最近的問題。
#[derive(Default)]
pub struct Sending {
    busy: HashSet<i64>,
    trouble: BTreeMap<i64, String>,
}

/// 等 AI 複核最多等這麼久，等不到就照送，不讓模型壞掉變成沒人知道
const AI_WAIT: i64 = 120;
/// 太久以前的警報（例如裝置補傳）不再通知
const STALE: i64 = 3600;

/// 這則通知要不要管這筆警報。
fn wants(channel: &Channel, event: &Event, site: Option<i64>, weekday: u32, minute: u32) -> bool {
    let route = &channel.route;
    channel.active
        && event.severity >= route.severity
        && (route.sites.is_empty() || site.is_some_and(|s| route.sites.contains(&s)))
        && (route.kinds.is_empty() || route.kinds.iter().any(|k| k == kinds::name(&event.kind)))
        && model::task::in_schedule(&route.schedule, weekday, minute)
}

pub fn message(event: &Event, time: &str, public_url: &str) -> Message {
    let name = kinds::name(&event.kind);
    let mut lines = vec![format!("時間：{time}")];
    if !event.detail.is_empty() {
        lines.push(event.detail.clone());
    }
    if !event.verdict_reason.is_empty() {
        lines.push(format!("AI 複核：{}，{}", event.verdict.label(), event.verdict_reason));
    }
    let link = if public_url.is_empty() {
        String::new()
    } else {
        format!("{}/#events?id={}", public_url.trim_end_matches('/'), event.id)
    };
    if !link.is_empty() {
        lines.push(link.clone());
    }
    Message {
        title: format!("【{}】{}：{name}", event.severity.label(), event.channel_name),
        text: lines.join("\n"),
        data: json!({"id": event.id, "kind": event.kind, "kind_name": name, "severity": event.severity, "camera": event.camera,
            "channel_name": event.channel_name, "happened_at": event.happened_at, "detail": event.detail, "verdict": event.verdict,
            "verdict_reason": event.verdict_reason, "areas": event.areas, "link": link}),
    }
}

impl Engine {
    pub(crate) fn send_notices(&self) -> store::Result<()> {
        let channels: BTreeMap<i64, Saved<Channel>> =
            self.store.docs::<Channel>()?.into_iter().map(|c| (c.id, c)).collect();
        let sites: BTreeMap<i64, i64> = self
            .store
            .docs::<Camera>()?
            .into_iter()
            .map(|c| (c.id, c.body.site))
            .collect();
        self.store.queue_notices(now(), |event| {
            if now() - event.happened_at > STALE {
                return Vec::new();
            }
            let local = self.store.local(event.happened_at);
            let site = event.camera.and_then(|c| sites.get(&c).copied());
            let (day, minute) = (local.weekday().number_from_monday(), local.hour() * 60 + local.minute());
            channels
                .iter()
                .filter(|(_, c)| wants(&c.body, event, site, day, minute))
                .map(|(id, _)| *id)
                .collect()
        })?;
        for id in self.store.waiting_channels()? {
            let Some(channel) = channels.get(&id).map(|c| c.body.clone()).filter(|c| c.active) else {
                for notice in self.store.waiting_notices(id)? {
                    self.store.close_notice(notice.id, "skipped", "通知已停用或刪除")?;
                }
                continue;
            };
            // 每個通知各送各的，一個沒回應不會拖到別的；上一輪還沒送完就等它
            if let Some(engine) = self.itself()
                && lock(&self.sending).busy.insert(id)
            {
                std::thread::spawn(move || {
                    let done = engine.send_to(id, &channel);
                    let mut sending = lock(&engine.sending);
                    sending.busy.remove(&id);
                    match done.unwrap_or_else(|e| Some(e.to_string())) {
                        Some(problem) => sending.trouble.insert(id, problem),
                        None => sending.trouble.remove(&id),
                    };
                });
            }
        }
        let trouble = {
            let mut sending = lock(&self.sending);
            sending.trouble.retain(|id, _| channels.contains_key(id));
            sending.trouble.values().cloned().collect::<Vec<_>>().join("；")
        };
        self.report("送通知", (!trouble.is_empty()).then_some(trouble));
        Ok(())
    }

    /// 送一個通知排著的東西。回傳要給人看的問題。
    fn send_to(&self, id: i64, channel: &Channel) -> store::Result<Option<String>> {
        for notice in self.store.waiting_notices(id)? {
            if self.stopping() {
                break;
            }
            // 沒送成的，每次多等一會兒再試
            if notice.tries > 0 && now() - notice.at < 10 << notice.tries {
                continue;
            }
            let event = self.store.event(notice.event)?;
            if channel.route.after_ai && event.image.is_some() {
                match event.verdict {
                    Verdict::None if now() - notice.at < AI_WAIT => continue,
                    Verdict::Rejected => {
                        self.store.close_notice(notice.id, "skipped", "AI 複核不同意")?;
                        continue;
                    }
                    _ => {}
                }
            }
            let quiet_since = event.happened_at - i64::from(channel.quiet);
            if channel.quiet > 0 && self.store.told_since(id, &event, quiet_since)? {
                self.store.close_notice(notice.id, "skipped", "剛通知過同樣的事")?;
                continue;
            }
            let time = self
                .store
                .local(event.happened_at)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string();
            match notify::send(&channel.net, &message(&event, &time, &self.options.public_url)) {
                Ok(()) => self.store.close_notice(notice.id, "sent", "")?,
                Err(e) => {
                    self.store.retry_notice(notice.id, &e.to_string())?;
                    // 這次連不上，後面的多半也一樣；下一輪再送
                    return Ok(Some(format!("「{}」送不出去：{e}", channel.name)));
                }
            }
        }
        Ok(None)
    }

    /// 關閉時讓正在送的那幾則送完，才不會重開後又送一次；最多等五秒。
    pub(crate) fn finish_sending(&self) {
        let until = Instant::now() + Duration::from_secs(5);
        while !lock(&self.sending).busy.is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[cfg(test)]
mod tests {
    use model::{Channel, Event, Net, Route, Severity, Slot, Status, Verdict};

    use super::{message, wants};

    fn event() -> Event {
        Event {
            id: 5,
            device: "d".into(),
            camera: Some(1),
            task: None,
            severity: Severity::Medium,
            detail: "區域內有 2 個".into(),
            kind: "EnterArea".into(),
            channel_id: "1".into(),
            channel_name: "門口".into(),
            happened_at: 0,
            received_at: 0,
            image: None,
            image_note: String::new(),
            areas: vec![],
            status: Status::Open,
            handled_at: None,
            verdict: Verdict::None,
            verdict_reason: String::new(),
            caption: String::new(),
            verdict_model: String::new(),
        }
    }

    #[test]
    fn a_channel_only_hears_what_it_asked_for() {
        let route = Route {
            severity: Severity::Medium,
            sites: vec![],
            kinds: vec![],
            schedule: vec![],
            after_ai: false,
        };
        let base = Channel {
            name: "n".into(),
            active: true,
            net: Net::Chat { url: "http://x".into() },
            route,
            quiet: 0,
        };
        let hears = |change: fn(&mut Channel), site| {
            let mut c = base.clone();
            change(&mut c);
            wants(&c, &event(), site, 3, 600)
        };
        assert!(hears(|_| {}, None));
        assert!(!hears(|c| c.active = false, None));
        assert!(!hears(|c| c.route.severity = Severity::High, None));
        assert!(
            hears(|c| c.route.sites = vec![2], Some(2))
                && !hears(|c| c.route.sites = vec![2], Some(3))
                && !hears(|c| c.route.sites = vec![2], None)
        );
        assert!(
            hears(|c| c.route.kinds = vec!["進入區域".into()], None)
                && !hears(|c| c.route.kinds = vec!["明火".into()], None)
        );
        assert!(!hears(
            |c| c.route.schedule = vec![Slot {
                days: vec![3],
                from: 700,
                to: 800
            }],
            None
        ));
        let text = message(&event(), "10:00", "http://hub/").text;
        assert!(text.contains("區域內有 2 個") && text.ends_with("http://hub/#events?id=5"));
    }
}
