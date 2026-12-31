//! 影像位址裡的帳號密碼：給畫面看之前換成星號，畫面送回來時再換回去。

const HIDDEN: &str = "***";
/// 這些設定看得到沒關係；其他不認得的一律當成祕密
const PLAIN: [&str; 14] = [
    "channel",
    "ch",
    "subtype",
    "stream",
    "streamtype",
    "resolution",
    "size",
    "width",
    "height",
    "fps",
    "profile",
    "codec",
    "unicast",
    "proto",
];
const ENDS: [char; 5] = ['&', ';', '?', '#', '/'];

struct Parts<'a> {
    scheme: &'a str,
    login: Option<&'a str>,
    host: &'a str,
    path: &'a str,
}

/// 密碼裡可能有斜線，所以認最後一個 @；寧可多遮，不能少遮。
fn parts(url: &str) -> Option<Parts<'_>> {
    let (scheme, rest) = url.split_once("://")?;
    let (login, rest) = rest.rsplit_once('@').map_or((None, rest), |(l, r)| (Some(l), r));
    let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    Some(Parts {
        scheme,
        login,
        host,
        path,
    })
}

/// 把 path 裡每個「名稱=值」的值交給 change。
fn values<'a>(path: &'a str, mut change: impl FnMut(&'a str, &'a str) -> String) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some((before, after)) = rest.split_once('=') {
        let start = before.rfind(|c: char| !c.is_ascii_alphanumeric()).map_or(0, |i| i + 1);
        let key = before.get(start..).unwrap_or_default();
        let (value, tail) = after.split_at(after.find(ENDS).unwrap_or(after.len()));
        out.push_str(before);
        out.push('=');
        out.push_str(&change(key, value));
        rest = tail;
    }
    out.push_str(rest);
    out
}

fn is_plain(key: &str, value: &str) -> bool {
    PLAIN.contains(&key.to_ascii_lowercase().as_str()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.')
}

fn join(scheme: &str, login: Option<&str>, host: &str, path: &str) -> String {
    let login = login.map(|l| format!("{l}@")).unwrap_or_default();
    format!("{scheme}://{login}{host}{path}")
}

/// 給畫面看的位址。
pub fn hide(url: &str) -> String {
    let Some(p) = parts(url) else {
        return url.to_owned();
    };
    let path = values(p.path, |key, value| {
        if value.is_empty() || is_plain(key, value) {
            value.to_owned()
        } else {
            HIDDEN.to_owned()
        }
    });
    join(p.scheme, p.login.map(|_| HIDDEN), p.host, &path)
}

/// 把畫面送回來的星號換回原本的帳號密碼。主機一樣才換，免得有人把主機改成自己的來騙出密碼。
pub fn restore(new: &str, old: &str) -> Result<String, &'static str> {
    if !new.contains(HIDDEN) {
        return Ok(new.to_owned());
    }
    if new == hide(old) {
        return Ok(old.to_owned());
    }
    let (Some(n), Some(o)) = (parts(new), parts(old)) else {
        return Err("請把 *** 換成真的帳號密碼");
    };
    if n.host != o.host {
        return Err("換了主機，請重新輸入帳號密碼");
    }
    let login = if n.login == Some(HIDDEN) { o.login } else { n.login };
    let mut known = Vec::new();
    values(o.path, |key, value| {
        known.push((key, value));
        String::new()
    });
    let mut missing = login.is_some_and(|l| n.login != Some(HIDDEN) && l.contains(HIDDEN));
    let path = values(n.path, |key, value| {
        if value != HIDDEN {
            return value.to_owned();
        }
        let same = known.iter().find(|(k, _)| *k == key);
        missing |= same.is_none();
        same.map_or_else(String::new, |(_, v)| (*v).to_owned())
    });
    if missing || (n.login == Some(HIDDEN) && o.login.is_none()) {
        return Err("請把 *** 換成真的帳號密碼");
    }
    Ok(join(n.scheme, login, n.host, &path))
}

/// 位址裡所有的祕密；拿來從錯誤訊息裡清掉。
pub fn secrets(url: &str) -> Vec<String> {
    let Some(p) = parts(url) else {
        return Vec::new();
    };
    let mut all: Vec<String> = p.login.map(str::to_owned).into_iter().collect();
    all.extend(
        p.login
            .and_then(|l| l.split_once(':'))
            .map(|(_, password)| password.to_owned()),
    );
    values(p.path, |key, value| {
        if !is_plain(key, value) {
            all.push(value.to_owned());
        }
        String::new()
    });
    all.retain(|s| s.len() > 2);
    all
}

#[cfg(test)]
mod tests {
    use super::{hide, restore};

    #[test]
    fn nothing_secret_is_shown() {
        for (url, shown) in [
            ("rtsp://a:b@10.0.0.9:554/live", "rtsp://***@10.0.0.9:554/live"),
            ("rtsp://a:b/c@10.0.0.9/live", "rtsp://***@10.0.0.9/live"),
            (
                "http://h/v.cgi?user=a&pwd=1234&channel=2",
                "http://h/v.cgi?user=***&pwd=***&channel=2",
            ),
            ("rtsp://h/user=a_password=b_channel=1.sdp", "rtsp://h/user=***"),
            ("http://h/v?channel=1_password=x", "http://h/v?channel=***"),
            ("rtsp://h/live", "rtsp://h/live"),
            ("video:a.mp4", "video:a.mp4"),
        ] {
            assert_eq!(hide(url), shown);
            assert_eq!(restore(shown, url).unwrap(), url, "沒改就要原樣留著");
        }
    }

    #[test]
    fn the_password_only_goes_back_to_the_same_host() {
        let old = "rtsp://a:s3cret@10.0.0.9/live?key=k1";
        assert_eq!(
            restore("rtsp://***@10.0.0.9/live2?key=***", old).unwrap(),
            "rtsp://a:s3cret@10.0.0.9/live2?key=k1"
        );
        assert_eq!(restore("rtsp://b:new@evil/x", old).unwrap(), "rtsp://b:new@evil/x");
        for trick in [
            "rtsp://***@evil/live",
            "rtsp://***@10.0.0.9:99/live",
            "rtsp://***@evil/@10.0.0.9/live",
            "http://evil/x?key=***#@10.0.0.9/",
            "http://evil/x?key=***",
            "rtsp://10.0.0.9/live?other=***",
            "***",
        ] {
            assert!(restore(trick, old).is_err(), "{trick}");
        }
        assert!(restore("rtsp://***@h/x", "rtsp://h/x").is_err());
    }
}
