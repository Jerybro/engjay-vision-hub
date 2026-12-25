//! 開機時把上次被強制結束留下的東西收好。

use std::path::Path;

use media::Segments;

use crate::Engine;

/// 上傳或剪片做到一半的暫存檔，重開之後就沒有用了。
fn drop_parts(folder: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().is_some_and(|x| x == "part" || x == "txt") {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

impl Engine {
    /// 要在攝影機開始錄之前做。
    pub(crate) fn recover(&self) -> store::Result<()> {
        for part in ["videos", "models", "clips"] {
            drop_parts(&self.store.folder().join(part))?;
        }
        for entry in std::fs::read_dir(self.store.folder().join("recordings"))? {
            let entry = entry?;
            let Some(camera) = entry.file_name().to_str().and_then(|n| n.parse::<i64>().ok()) else {
                continue;
            };
            for mut run in Segments::left_behind(&entry.path())? {
                self.keep(camera, &run.finished()?)?;
                for file in run.files()? {
                    if !self.store.has_recording(&format!("{camera}/{file}"))? {
                        std::fs::remove_file(entry.path().join(file))?; // 沒寫完的打不開
                    }
                }
                run.forget_list()?;
            }
        }
        Ok(())
    }
}
