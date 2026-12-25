//! 錄影分段：ffmpeg 每完成一段，就在清單裡加一行。

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// 一段存好的錄影，時間是秒。
#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub file: String,
    pub start: i64,
    pub end: i64,
    pub bytes: i64,
}

pub struct Segments {
    folder: PathBuf,
    list: PathBuf,
    read: usize,
}

impl Segments {
    /// run 是這次啟動的代號，不同次的檔名才不會撞在一起。
    pub fn new(folder: &Path, run: i64) -> Self {
        Self {
            folder: folder.to_owned(),
            list: folder.join(format!("{run}.csv")),
            read: 0,
        }
    }

    pub fn arguments(&self, run: i64) -> Vec<String> {
        let text = |p: PathBuf| p.to_string_lossy().into_owned();
        let mut all: Vec<String> = "-f segment -segment_time 60 -reset_timestamps 1 -segment_format mp4 \
             -segment_format_options movflags=+faststart -segment_list_type csv -segment_list"
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        all.extend([
            text(self.list.clone()),
            text(self.folder.join(format!("{run}-%06d.mp4"))),
        ]);
        all
    }

    /// 上次之後新完成的。結束時間用檔案最後寫入的時間，長度用清單上的，所以不受攝影機自己的時鐘影響。
    pub fn finished(&mut self) -> std::io::Result<Vec<Segment>> {
        let text = match std::fs::read_to_string(&self.list) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut new = Vec::new();
        // 最後一行沒有換行代表還沒寫完
        let whole = text.rsplit_once('\n').map_or("", |(lines, _)| lines);
        for line in whole.lines().skip(self.read) {
            self.read += 1;
            let mut parts = line.split(',');
            let (Some(file), Some(Ok(from)), Some(Ok(to))) = (
                parts.next(),
                parts.next().map(str::parse::<f64>),
                parts.next().map(str::parse::<f64>),
            ) else {
                continue;
            };
            let Ok(about) = std::fs::metadata(self.folder.join(file)) else {
                continue; // 檔案已經不在，登記了也放不出來
            };
            let end = about
                .modified()?
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64);
            let length = ((to - from).round() as i64).max(1);
            new.push(Segment {
                file: file.to_owned(),
                start: end - length,
                end,
                bytes: about.len() as i64,
            });
        }
        Ok(new)
    }

    /// 程式被強制結束時留下的：清單上寫好的認回來，沒寫完的打不開，刪掉。
    pub fn left_behind(folder: &Path) -> std::io::Result<Vec<Self>> {
        let entries = match std::fs::read_dir(folder) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            other => other?,
        };
        let mut all = Vec::new();
        for entry in entries {
            let list = entry?.path();
            if list.extension().is_some_and(|x| x == "csv") {
                all.push(Self {
                    folder: folder.to_owned(),
                    list,
                    read: 0,
                });
            }
        }
        Ok(all)
    }

    /// 這次啟動寫出來的所有影片檔。
    pub fn files(&self) -> std::io::Result<Vec<String>> {
        let run = self.list.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let mut all = Vec::new();
        for entry in std::fs::read_dir(&self.folder)? {
            let name = entry?.file_name().to_string_lossy().into_owned();
            if name.ends_with(".mp4") && name.split_once('-').is_some_and(|(r, _)| r == run) {
                all.push(name);
            }
        }
        Ok(all)
    }

    pub fn forget_list(&self) -> std::io::Result<()> {
        match std::fs::remove_file(&self.list) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}
