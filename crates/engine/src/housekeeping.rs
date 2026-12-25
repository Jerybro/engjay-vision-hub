//! 清掉過期的錄影，看硬碟夠不夠，記下電腦目前的負擔。

use std::path::Path;

use model::Camera;
use serde::Serialize;
use sysinfo::{Disks, System};

use crate::{Engine, lock, now};

const DAY: i64 = 86_400;
/// 剩不到 5%，而且不到 20 GB 才算快滿；大硬碟的 5% 還很多，不該刪錄影
const LEAST_PERCENT: u64 = 5;
const LEAST_BYTES: u64 = 20 << 30;
const AT_ONCE: usize = 200;
/// 畫面描述留幾天
const SCENES: i64 = 30;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Machine {
    pub cpu_percent: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub disk_free: u64,
    pub disk_total: u64,
    pub recording_bytes: i64,
}

const fn nearly_full(free: u64, total: u64) -> bool {
    free < total / 100 * LEAST_PERCENT && free < LEAST_BYTES
}

fn disk(folder: &Path) -> Result<(u64, u64), String> {
    let folder = std::path::absolute(folder).map_err(|e| e.to_string())?;
    let disks = Disks::new_with_refreshed_list().map_err(|e| e.to_string())?;
    // 掛載點最長的那一個才是真正放資料的硬碟
    let ours = disks.iter().filter(|d| folder.starts_with(d.mount_point()));
    let ours = ours
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .ok_or("找不到放資料的硬碟")?;
    Ok((ours.available_space(), ours.total_space()))
}

fn measure(folder: &Path) -> Result<Machine, String> {
    let mut system = System::new().map_err(|e| e.to_string())?;
    system.refresh_memory();
    system.refresh_cpu_usage();
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    system.refresh_cpu_usage();
    let (disk_free, disk_total) = disk(folder)?;
    Ok(Machine {
        cpu_percent: system.global_cpu_usage(),
        memory_used: system.used_memory(),
        memory_total: system.total_memory(),
        disk_free,
        disk_total,
        recording_bytes: 0,
    })
}

impl Engine {
    pub(crate) fn keep_house(&self) -> store::Result<()> {
        // 量不到就不亂猜，也不會因此刪東西
        let (machine, problem) =
            measure(self.store.folder()).map_or_else(|e| (Machine::default(), Some(e)), |m| (m, None));
        self.report("電腦狀態", problem);
        let (disk_free, disk_total) = (machine.disk_free, machine.disk_total);
        *lock(&self.machine) = Machine {
            recording_bytes: self.store.recording_bytes()?,
            ..machine
        };
        let cameras = self.store.docs::<Camera>()?;
        for camera in &cameras {
            self.store
                .drop_recordings(Some(camera.id), now() - i64::from(camera.body.keep_days) * DAY, AT_ONCE)?;
        }
        // 攝影機刪了就沒有自己的天數，用預設的
        for camera in self.store.removed_cameras()? {
            self.store
                .drop_recordings(Some(camera), now() - i64::from(model::KEEP_DAYS) * DAY, AT_ONCE)?;
        }
        self.store.drop_scenes(now() - SCENES * DAY, AT_ONCE)?;
        let low = nearly_full(disk_free, disk_total);
        if low {
            // 不讓硬碟滿了連警報都存不進去。
            // 一次刪幾段，下一輪再看夠不夠；最近一小時的一定留著
            self.store.drop_recordings(None, now() - 3600, 20)?;
        }
        self.report("硬碟", low.then(|| "快滿了，正在先刪最舊的錄影".into()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::nearly_full;

    const GB: u64 = 1 << 30;

    #[test]
    fn only_a_nearly_full_disk_loses_recordings() {
        assert!(nearly_full(2 * GB, 64 * GB));
        assert!(!nearly_full(5 * GB, 64 * GB));
        assert!(!nearly_full(90 * GB, 2000 * GB), "大硬碟剩 90 GB 還很夠");
        assert!(nearly_full(10 * GB, 2000 * GB));
        assert!(!nearly_full(0, 0), "量不到就不刪");
    }
}
