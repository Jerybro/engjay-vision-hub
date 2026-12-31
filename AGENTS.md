開發準則正本在公司內部版本庫，動手前先讀；這裡只寫本專案的事。

# 視覺平台

- 一個指令跑完全部檢查：`cargo all-checks`（架構、排版、寫法、測試）。沒過不准提交；裝好勾子：`git config core.hooksPath githooks`。
- 分層登記在 `crates/checks/src/guard.rs` 的 `LAYERS`，只准上層用下層。加一個 crate 要先登記。
- 只有 `store` 碰資料庫與資料檔。網頁請求只能經過 `web::Gate` 讀寫，慢的工作才不會卡住服務。
- 從外面讀進來的值用 `model::Reading`；不確定就進「看不懂的上報」，不猜。
- 畫面文字一律用 `static/base.js` 的 `el()`、`fill()` 放進去，不拼 HTML 字串。
- 看得見的文字用繁體中文、白話。版本庫不放密碼、裝置位址、現場影像、模型檔。
- 加一頁或改頁面，要登記在 `crates/hub/tests/pages.rs` 的 `PAGES`；檢查會用瀏覽器真的開一次。
- 加 API 用 `mod.rs` 的 `Paths::at`，一定要寫最低身分。加功能或補缺口時，同一次改好 `docs/comparison.md`。
