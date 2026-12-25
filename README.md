# 視覺平台

把攝影機和邊緣 AI 裝置接在一起：看即時影像、錄影、設定 AI 任務、處理警報、出報表、訓練自己的模型。
一個執行檔，資料留在自己的電腦。用 Rust 寫，畫面不用另外建置。

和其他平台的逐項比較，包括還沒做的，寫在 [docs/comparison.md](docs/comparison.md)。

![總覽](docs/images/home.png)

| 警報 | 報表 |
|---|---|
| ![警報](docs/images/events.png) | ![報表](docs/images/report.png) |

截圖是示範資料，攝影機畫面是程式畫的，不是現場。

## 先試用

需要 [Rust](https://rustup.rs) 1.88 以上和 [ffmpeg](https://ffmpeg.org)。

```
cargo run --release -- demo
```

打開 http://localhost:8720 。攝影機畫面是程式畫的，警報是假資料，放在 `demo-data`，不會碰到正式資料。

## 正式使用

設好 `HUB_PASSWORD`（第一次會用它建立帳號 `admin`）和 `HUB_HOST=0.0.0.0`，再執行：

```
cargo run --release
```

沒有帳號時，只有這台電腦連得進來。這裡不做 HTTPS；要從外面連，前面請放一層有 HTTPS 的代理，並先建好帳號，不要直接開到網際網路。

| 環境變數 | 用途 | 預設 |
|---|---|---|
| `HUB_HOST`、`HUB_PORT` | 開在哪裡 | `127.0.0.1`、`8720` |
| `HUB_DATA` | 資料夾 | `data` |
| `HUB_PASSWORD` | 第一次建立 `admin` 的密碼 | |
| `HUB_TIMEZONE` | 報表和排程的時區 | `Asia/Taipei` |
| `HUB_PUBLIC_URL` | 通知裡的連結開頭 | |
| `HUB_FFMPEG` | ffmpeg 的位置 | `ffmpeg` |
| `HUB_ONNXRUNTIME` | ONNX Runtime 函式庫的位置，找物件要用 | |
| `HUB_VLM_URL`、`HUB_VLM_MODEL`、`HUB_VLM_KEY` | 看圖模型（OpenAI 相容介面） | |
| `HUB_EMBED_MODEL` | 用意思找畫面的模型，和看圖模型同一個服務 | |
| `HUB_TRAINER` | 訓練程式 | |

忘記密碼：設好 `HUB_PASSWORD` 再執行 `cargo run --release -- admin`。

## AI 要另外準備

**找物件**：下載 [ONNX Runtime](https://github.com/microsoft/onnxruntime/releases)，把 `HUB_ONNXRUNTIME` 指到函式庫檔案；有 NVIDIA 顯示卡就用 GPU 版。
模型在「模型」頁上傳，收 YOLO 輸出格式的 ONNX。這裡不附模型：很多 YOLO 權重是 AGPL 授權，商用前請先確認條款。

**看圖模型**：OpenAI 相容的服務，本機或雲端都可以。用雲端的話，畫面會傳出去。

**訓練**：`HUB_TRAINER` 填一個指令，平台會執行「指令 資料夾 輸出.onnx」。資料夾裡有 `data.yaml` 和 YOLO 格式的影像與標註；程式成功時結束碼是 0，並寫好輸出檔。

## 接攝影機和裝置

- 攝影機：填 RTSP 或 HTTP 位址，存好後密碼不會再顯示。
- 會自己送警報的 AI 裝置：在「系統與帳號」登記，把產生的網址填進裝置的上報平台。
- 其他程式：在「系統與帳號」產生金鑰，請求加上 `Authorization: Bearer 金鑰`。要即時收到新警報，接 `/api/events/stream`（SSE）。

## 限制

- 只有一台電腦，沒有備援。
- 偵測和看圖都會漏、會錯，不能代替消防、保全或人員巡檢。
- 警報影像可以把頭部打馬賽克，錄影和即時畫面不會。
- 錄影和拍攝要符合當地的個資規定。

## 還沒驗證的

這些只用假的服務或自己做的影片測過，用之前請先試：真的 RTSP 攝影機、真的 LINE／Teams／信箱通知、真的看圖模型服務、各廠牌裝置的上報格式。

## 開發

`cargo all-checks` 跑完全部檢查，要有 ffmpeg 和 Chrome 或 Edge（或用 `HUB_BROWSER` 指定）。規則寫在 [AGENTS.md](AGENTS.md)。
