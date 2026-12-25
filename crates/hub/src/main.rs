#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "這是指令列程式，訊息就是印給人看的"
)]

mod demo;

use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use store::Store;
use web::{App, Settings};

const HELP: &str = "用法：
  hub               啟動視覺平台
  hub device 名稱   登記一台裝置，印出要填進裝置的網址
  hub admin         忘記密碼時，用 HUB_PASSWORD 重設帳號 admin
  hub demo          用示範資料啟動，不碰正式資料
設定用環境變數，見 README。";

type Failure = Box<dyn std::error::Error>;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        [] => settings().and_then(serve),
        ["demo"] => settings().and_then(|s| {
            let s = s.with_data("demo-data".into());
            demo::fill(&Store::open(s.data(), s.zone())?, now())?;
            serve(s)
        }),
        ["admin"] => settings().and_then(|s| {
            web::reset_admin(&Store::open(s.data(), s.zone())?, &s, now())?;
            println!("帳號 admin 的密碼已改成 HUB_PASSWORD 的內容");
            Ok(())
        }),
        ["device", name] if !name.trim().is_empty() => settings().and_then(|s| device(&s, name.trim())),
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn settings() -> Result<Settings, Failure> {
    Ok(Settings::read(|name| std::env::var(name).ok())?)
}

fn device(settings: &Settings, name: &str) -> Result<(), Failure> {
    let token = Store::open(settings.data(), settings.zone())?.add_device(name, now())?;
    println!("在裝置的「上報平台」填這個網址（只顯示這一次）：");
    println!("http://<這台電腦的 IP>:{}/ingest/{token}", settings.address().port());
    Ok(())
}

fn serve(settings: Settings) -> Result<(), Failure> {
    let address = settings.address();
    if let Some(library) = settings.onnx_runtime() {
        detect::load_runtime(library).map_err(|e| format!("HUB_ONNXRUNTIME 載入失敗：{e}"))?;
    }
    let app = App::new(settings.clone(), Store::open(settings.data(), settings.zone())?)?;
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let listener = tokio::net::TcpListener::bind(address)
                .await
                .map_err(|e| format!("無法使用 {address}：{e}"))?;
            println!("視覺平台已啟動：http://{address}（按 Ctrl+C 停止）");
            web::serve(listener, app).await?;
            Ok(())
        })
}
