//! 密碼和權杖存進來之後就不再給畫面看。畫面送回同樣的星號，就代表沒有改。

use model::{Camera, Channel, Net, address};

const HIDDEN: &str = "••••••••";

pub fn hide_camera(mut camera: Camera) -> Camera {
    camera.url = address::hide(&camera.url);
    camera
}

pub fn keep_camera(new: &mut Camera, old: Option<&Camera>) -> Result<(), &'static str> {
    new.url = address::restore(&new.url, old.map_or("", |o| &o.url))?;
    Ok(())
}

fn secret(net: &mut Net) -> Option<&mut String> {
    match net {
        Net::Line { token, .. } => Some(token),
        Net::Email { password, .. } => Some(password),
        Net::Webhook { .. } | Net::Chat { .. } => None,
    }
}

pub fn hide_channel(mut channel: Channel) -> Channel {
    if let Some(text) = secret(&mut channel.net).filter(|t| !t.is_empty()) {
        HIDDEN.clone_into(text);
    }
    channel
}

/// 要送去的地方一樣，才沿用舊的密碼；換了種類或郵件主機就要重新輸入，免得有人改成自己的主機來騙出來。
fn same_place(new: &Net, old: &Net) -> bool {
    match (new, old) {
        (Net::Line { .. }, Net::Line { .. }) => true,
        (Net::Email { host: a, port: p, .. }, Net::Email { host: b, port: q, .. }) => (a, p) == (b, q),
        _ => false,
    }
}

pub fn keep_channel(new: &mut Channel, old: Option<&Channel>) -> Result<(), &'static str> {
    let same = old.is_some_and(|old| same_place(&new.net, &old.net));
    let Some(text) = secret(&mut new.net).filter(|t| *t == HIDDEN) else {
        return Ok(());
    };
    let mut old = old.filter(|_| same).map(|o| o.net.clone());
    let kept = old.as_mut().and_then(secret);
    text.clone_from(kept.ok_or("換了送出的方式或主機，請重新輸入密碼或權杖")?);
    Ok(())
}
