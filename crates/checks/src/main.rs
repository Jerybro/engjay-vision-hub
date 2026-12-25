//! 唯一的檢查入口：`cargo all-checks`。任何一項沒過或沒跑起來都算不通過。
//! `cargo all-checks guard` 只跑架構檢查，存檔時用。
#![expect(clippy::print_stdout, reason = "這是給人看結果的指令")]

mod guard;

use std::path::Path;
use std::process::{Command, ExitCode};

const STEPS: [(&str, &[&str]); 3] = [
    ("排版", &["fmt", "--all", "--check"]),
    (
        "寫法",
        &["clippy", "-q", "--workspace", "--all-targets", "--", "-D", "warnings"],
    ),
    ("測試", &["test", "-q", "--workspace", "--no-fail-fast"]),
];

fn cargo(args: &[&str], root: &Path) -> bool {
    match Command::new("cargo").args(args).current_dir(root).status() {
        Ok(status) => status.success(),
        Err(error) => {
            println!("cargo 跑不起來：{error}");
            false
        }
    }
}

fn main() -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let only_guard = std::env::args().nth(1).as_deref() == Some("guard");
    let steps = if only_guard { &[][..] } else { &STEPS[..] };

    let mut passed = 0;
    match guard::check(&root) {
        Ok(seen) if seen.problems.is_empty() => {
            println!("[通過] 架構：看了 {} 個檔、{} 個 crate", seen.files, seen.crates);
            passed += 1;
        }
        Ok(seen) => println!("[不通過] 架構\n{}", seen.problems.join("\n")),
        Err(error) => println!("[不通過] 架構檢查沒跑起來：{error}"),
    }
    for (name, args) in steps {
        let ok = cargo(args, &root);
        println!("[{}] {name}", if ok { "通過" } else { "不通過" });
        passed += usize::from(ok);
    }
    let expected = steps.len() + 1;
    println!("應跑 {expected} 項，通過 {passed} 項");
    if passed == expected {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
