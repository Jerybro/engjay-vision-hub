use std::sync::Arc;

use store::Store;

use crate::error::ApiError;

/// 網頁請求只能經過這裡碰資料，一律移到背景執行緒；直接拿 Store 是編譯不過的，所以慢的查詢卡不住整個服務。
pub struct Gate(Arc<Store>);

impl Gate {
    pub fn new(store: Arc<Store>) -> Self {
        Self(store)
    }

    pub async fn run<T, E>(&self, work: impl FnOnce(&Store) -> Result<T, E> + Send + 'static) -> Result<T, ApiError>
    where
        T: Send + 'static,
        ApiError: From<E>,
        E: Send + 'static,
    {
        self.run_shared(move |s| work(s)).await
    }

    /// 給要把 Store 帶進另一條執行緒的長工作。
    pub async fn run_shared<T, E>(
        &self,
        work: impl FnOnce(&Arc<Store>) -> Result<T, E> + Send + 'static,
    ) -> Result<T, ApiError>
    where
        T: Send + 'static,
        ApiError: From<E>,
        E: Send + 'static,
    {
        let store = Arc::clone(&self.0);
        match tokio::task::spawn_blocking(move || work(&store)).await {
            Ok(done) => done.map_err(ApiError::from),
            Err(_crashed) => Err(ApiError::internal()),
        }
    }
}
