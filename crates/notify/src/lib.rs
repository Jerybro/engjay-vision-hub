//! 把一則訊息送出去。送給誰、什麼時候送由上層決定。

use std::time::Duration;

use lettre::message::Mailbox;
use lettre::transport::smtp::authentication::Credentials;
use lettre::{Message as Mail, SmtpTransport, Transport};
use model::Net;
use serde_json::{Value, json};

const TIMEOUT: Duration = Duration::from_secs(15);
const LINE: &str = "https://api.line.me/v2/bot/message/push";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("連不上：{0}")]
    Offline(String),
    #[error("對方不收（狀態 {0}）")]
    Refused(u16),
    #[error("郵件位址不對：{0}")]
    Address(#[from] lettre::address::AddressError),
    #[error("郵件內容不對：{0}")]
    Mail(#[from] lettre::error::Error),
    #[error("郵件主機拒絕或連不上：{0}")]
    Smtp(#[from] lettre::transport::smtp::Error),
}

pub struct Message {
    pub title: String,
    pub text: String,
    /// 給 Webhook 的完整內容
    pub data: Value,
}

pub fn send(net: &Net, message: &Message) -> Result<(), Error> {
    let plain = format!("{}\n{}", message.title, message.text);
    match net {
        Net::Webhook { url } => post(url, None, &message.data),
        Net::Chat { url } => post(url, None, &json!({"text": plain})),
        Net::Line { token, to } => post(
            LINE,
            Some(token),
            &json!({"to": to, "messages": [{"type": "text", "text": plain}]}),
        ),
        Net::Email {
            host,
            port,
            user,
            password,
            from,
            to,
        } => {
            let mut mail = Mail::builder().from(from.parse::<Mailbox>()?).subject(&message.title);
            for one in to {
                mail = mail.to(one.parse::<Mailbox>()?);
            }
            let mail = mail.body(message.text.clone())?;
            // 465 一開始就加密；其他埠連上後一定要轉成加密，轉不了就不送，不用明碼送密碼
            let secure = if *port == 465 {
                SmtpTransport::relay(host)?
            } else {
                SmtpTransport::starttls_relay(host)?
            };
            let mut mailer = secure.port(*port).timeout(Some(TIMEOUT));
            if !user.is_empty() {
                mailer = mailer.credentials(Credentials::new(user.clone(), password.clone()));
            }
            mailer.build().send(&mail)?;
            Ok(())
        }
    }
}

fn post(url: &str, token: Option<&str>, body: &Value) -> Result<(), Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .into();
    let mut request = agent.post(url);
    if let Some(token) = token {
        request = request.header("Authorization", format!("Bearer {token}"));
    }
    // 錯誤訊息可能帶網址，網址裡常有金鑰，所以只說種類
    let reply = request
        .send_json(body)
        .map_err(|e| Error::Offline(reason(&e).to_owned()))?;
    match reply.status().as_u16() {
        200..=299 => Ok(()),
        code => Err(Error::Refused(code)),
    }
}

fn reason(error: &ureq::Error) -> &'static str {
    match error {
        ureq::Error::Timeout(_) => "等太久沒回應",
        ureq::Error::HostNotFound => "找不到這個主機",
        ureq::Error::BadUri(_) => "網址不對",
        _ => "網路或憑證有問題",
    }
}
