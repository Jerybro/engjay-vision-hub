//! 收裝置上報：全部加起來有上限，免得小主機的記憶體被塞滿；又不讓一台慢的裝置擋住別台。

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use axum::body::Body;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_stream::StreamExt;

/// 一份最多多大
const EACH: usize = 24 * 1024 * 1024;
/// 全部正在收的加起來最多多大。收到多少才算多少，只連著不送的不占位置
const ALL: usize = 4 * EACH;
/// 同一台裝置同時收幾份；多的排隊，占不滿全部
const PER_DEVICE: usize = 2;

/// 收好的內容占著的位置；用完就還。
pub type Held = (Option<OwnedSemaphorePermit>, OwnedSemaphorePermit);

pub struct Receiving {
    bytes: Arc<Semaphore>,
    devices: Mutex<HashMap<i64, Arc<Semaphore>>>,
}

impl Default for Receiving {
    fn default() -> Self {
        Self {
            bytes: Arc::new(Semaphore::new(ALL)),
            devices: Mutex::default(),
        }
    }
}

impl Receiving {
    /// 太大或中途斷線就是 None。
    pub async fn take(&self, device: i64, body: Body) -> Option<(Vec<u8>, Held)> {
        let turns = {
            let mut all = self.devices.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(
                all.entry(device)
                    .or_insert_with(|| Arc::new(Semaphore::new(PER_DEVICE))),
            )
        };
        let turn = turns.acquire_owned().await.ok()?;
        let mut held: Option<OwnedSemaphorePermit> = None;
        let mut data = Vec::new();
        let mut stream = body.into_data_stream();
        while let Some(piece) = stream.next().await {
            let piece = piece.ok()?;
            if data.len() + piece.len() > EACH {
                return None;
            }
            let more = Arc::clone(&self.bytes)
                .acquire_many_owned(piece.len() as u32)
                .await
                .ok()?;
            match held.as_mut() {
                Some(all) => all.merge(more),
                None => held = Some(more),
            }
            data.extend_from_slice(&piece);
        }
        Some((data, (held, turn)))
    }
}
