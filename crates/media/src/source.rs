//! 影像來源，以及怎麼叫 ffmpeg 開它。

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::Error;

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Rtsp(String),
    Http(String),
    /// 上傳的影片，循環播放當成攝影機
    File(PathBuf),
    /// 程式畫的測試畫面
    Pattern(u32),
}

impl Source {
    /// 位址只認這幾種；影片檔只能是 videos 資料夾裡的檔名，不能帶路徑。
    pub fn parse(url: &str, videos: &Path) -> Option<Self> {
        if url.starts_with("rtsp://") || url.starts_with("rtsps://") {
            return Some(Self::Rtsp(url.to_owned()));
        }
        if url.starts_with("http://") || url.starts_with("https://") {
            return Some(Self::Http(url.to_owned()));
        }
        if let Some(name) = url.strip_prefix("video:") {
            let plain = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':']);
            return plain.then(|| Self::File(videos.join(name)));
        }
        url.strip_prefix("demo:")?.parse().ok().map(Self::Pattern)
    }

    pub(crate) fn input(&self) -> Vec<String> {
        let words = |text: &str| text.split(' ').map(str::to_owned).collect::<Vec<_>>();
        match self {
            Self::Rtsp(url) => [
                words("-hwaccel auto -rtsp_transport tcp -timeout 10000000 -i"),
                vec![url.clone()],
            ]
            .concat(),
            // 只給網路協定：播放清單裡如果寫了本機檔案路徑，ffmpeg 會拒絕
            Self::Http(url) => [
                words("-hwaccel auto -protocol_whitelist http,https,tcp,tls,crypto -rw_timeout 10000000 -i"),
                vec![url.clone()],
            ]
            .concat(),
            Self::File(path) => [
                words("-re -stream_loop -1 -i"),
                vec![path.to_string_lossy().into_owned()],
            ]
            .concat(),
            Self::Pattern(seed) => {
                let picture = format!("testsrc2=size=1280x720:rate=10,hue=h={}", seed * 47 % 360);
                [words("-re -f lavfi -i"), vec![picture]].concat()
            }
        }
    }

    /// 攝影機送來的已經壓縮好，直接存最省；其他的要重新壓縮瀏覽器才放得出來。
    pub(crate) fn recording_codec(&self) -> &'static [&'static str] {
        match self {
            Self::Rtsp(_) => &["-c:v", "copy"],
            _ => &[
                "-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p", "-g", "20",
            ],
        }
    }

    /// ffmpeg 的訊息會帶出整個位址，裡面可能有密碼，先拿掉。
    pub(crate) fn clean(&self, message: &str) -> String {
        match self {
            Self::Rtsp(url) | Self::Http(url) => {
                let hidden = message.replace(url.as_str(), "（影像位址）");
                let login = url
                    .split_once("://")
                    .and_then(|(_, rest)| rest.rsplit_once('@'))
                    .map(|(login, _)| login);
                login.map_or(hidden.clone(), |login| hidden.replace(login, "***"))
            }
            Self::File(_) | Self::Pattern(_) => message.to_owned(),
        }
    }
}

/// 不跳出視窗、不讀鍵盤的 ffmpeg。
pub(crate) fn command(ffmpeg: &Path) -> Command {
    let mut command = Command::new(ffmpeg);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(NO_WINDOW);
    }
    command.args(["-hide_banner", "-loglevel", "error"]);
    command
}

/// 等它做完；超過時間就停掉它。
pub(crate) fn wait(child: &mut Child, limit: Duration) -> Result<bool, Error> {
    let until = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        if Instant::now() > until {
            child.kill()?;
            child.wait()?;
            return Err(Error::TooSlow);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// 抓一張畫面，用來測試位址對不對。
pub fn snapshot(ffmpeg: &Path, source: &Source) -> Result<Vec<u8>, Error> {
    let mut child = command(ffmpeg)
        .args(source.input())
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale='min(1280,iw)':-2",
            "-q:v",
            "4",
            "-f",
            "image2pipe",
            "-c:v",
            "mjpeg",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(Error::NoFfmpeg)?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut data = Vec::new();
            pipe.map_or(Ok(0), |mut p| p.read_to_end(&mut data)).map(|_| data)
        })
    };
    let out = read(out.map(|p| Box::new(p) as _));
    let err = read(err.map(|p| Box::new(p) as _));
    let good = wait(&mut child, Duration::from_secs(15))?;
    let take = |t: std::thread::JoinHandle<std::io::Result<Vec<u8>>>| t.join().unwrap_or_else(|_| Ok(Vec::new()));
    let picture = take(out)?;
    if good && picture.starts_with(b"\xff\xd8\xff") {
        return Ok(picture);
    }
    let message = String::from_utf8_lossy(&take(err)?).into_owned();
    let last = message.lines().last().unwrap_or("沒有畫面");
    Err(Error::Failed(source.clean(last)))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Source;

    #[test]
    fn only_known_sources_and_no_path_tricks() {
        let parse = |url| Source::parse(url, Path::new("videos"));
        assert_eq!(parse("rtsp://a/b"), Some(Source::Rtsp("rtsp://a/b".into())));
        assert_eq!(parse("demo:3"), Some(Source::Pattern(3)));
        for bad in [
            "file:///etc/passwd",
            "video:../hub.db",
            "video:c:\\x",
            "video:",
            "video:.x",
            "concat:a|b",
            "C:\\a.mp4",
            "",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn error_messages_never_carry_the_password() {
        let source = Source::Rtsp("rtsp://admin:s3cret@10.0.0.9/live".into());
        let text = source.clean("rtsp://admin:s3cret@10.0.0.9/live: 401; tried admin:s3cret");
        assert!(!text.contains("s3cret"), "{text}");
    }
}
