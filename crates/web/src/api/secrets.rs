//! 密碼和權杖存進來之後就不再給畫面看。畫面送回同樣的星號，就代表沒有改。

use model::{Camera, Channel, Net, docs::hide_password};

const HIDDEN: &str = "••••••••";

pub fn hide_camera(mut camera: Camera) -> Camera {
    camera.url = hide_password(&camera.url);
    camera
}

pub fn keep_camera(new: &mut Camera, old: &Camera) {
    if new.url == hide_password(&old.url) {
        new.url.clone_from(&old.url);
    }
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

/// 換了郵件主機就要重新輸入密碼，免得有人把主機改成自己的來騙出原本的密碼。
pub fn keep_channel(new: &mut Channel, old: &Channel) -> Result<(), &'static str> {
    let mut old = old.net.clone();
    if let (
        Net::Email {
            host: a,
            port: p,
            password,
            ..
        },
        Net::Email { host: b, port: q, .. },
    ) = (&new.net, &old)
        && password == HIDDEN
        && (a, p) != (b, q)
    {
        return Err("換了郵件主機，請重新輸入密碼");
    }
    if let Some(text) = secret(&mut new.net).filter(|t| *t == HIDDEN) {
        match secret(&mut old) {
            Some(kept) => text.clone_from(kept),
            None => return Err("請重新輸入密碼或權杖"),
        }
    }
    Ok(())
}
