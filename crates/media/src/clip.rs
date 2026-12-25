//! 從幾段錄影剪出一段，重新壓縮成瀏覽器都放得出來的格式。

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use crate::Error;
use crate::source::{command, wait};

pub struct Piece {
    pub file: PathBuf,
    pub start: i64,
    pub end: i64,
}

/// 有 NVIDIA 顯示卡就用它壓，不行再用處理器。
const ENCODERS: [&[&str]; 2] = [
    &["-c:v", "h264_nvenc", "-cq", "26"],
    &["-c:v", "libx264", "-preset", "veryfast", "-crf", "24"],
];

/// pieces 要照時間排好。中間沒錄到的空檔會直接接過去。
pub fn export(ffmpeg: &Path, pieces: &[Piece], from: i64, to: i64, target: &Path) -> Result<(), Error> {
    let first = pieces.first().ok_or_else(|| Error::Failed("這段時間沒有錄影".into()))?;
    let list = target.with_extension("txt");
    let mut text = String::from("ffconcat version 1.0\n");
    for piece in pieces {
        let path = std::path::absolute(&piece.file)?
            .to_string_lossy()
            .replace('\\', "/")
            .replace('\'', r"'\''");
        text.push_str(&format!("file 'file:{path}'\n"));
        // 每一段只取需要的部分
        text.push_str(&format!(
            "inpoint {}\noutpoint {}\n",
            (from - piece.start).max(0),
            (to - piece.start).min(piece.end - piece.start)
        ));
    }
    std::fs::write(&list, text)?;
    let part = target.with_extension("part");
    let limit = Duration::from_secs(60 + (to - first.start.max(from)).unsigned_abs());
    let mut done = Err(Error::Failed("剪輯失敗".into()));
    for encoder in ENCODERS {
        let mut child = command(ffmpeg)
            .args(["-y", "-f", "concat", "-safe", "0", "-i"])
            .arg(&list)
            .args(encoder)
            .args([
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
            ])
            .arg(&part)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(Error::NoFfmpeg)?;
        // 顯示卡壓不動或卡住，都換處理器再試
        match wait(&mut child, limit) {
            Ok(true) => {
                done = std::fs::rename(&part, target).map_err(Error::from);
                break;
            }
            Ok(false) => {}
            Err(e) => done = Err(e),
        }
    }
    std::fs::remove_file(&list)?;
    if done.is_err() && part.exists() {
        std::fs::remove_file(&part)?;
    }
    done
}
