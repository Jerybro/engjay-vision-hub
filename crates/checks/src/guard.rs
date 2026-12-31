//! 編譯器和 clippy 看不到的架構規則：分層方向、每個 crate 都套用共同規則、檔案長度、拿錯誤文字做判斷。

use std::fs;
use std::io;
use std::path::Path;

/// 數字小的在下面；只准上層用下層，同一層互不相用。新增 crate 要先在這裡登記。
const LAYERS: [(&str, u8); 17] = [
    ("model", 0),
    ("store", 1),
    ("brain", 1),
    ("media", 1),
    ("rules", 1),
    ("detect", 2),
    ("notify", 1),
    ("ingest", 2),
    ("search", 2),
    ("report", 2),
    ("verify", 2),
    ("dataset", 3),
    ("engine", 3),
    ("assist", 3),
    ("web", 4),
    ("hub", 5),
    ("checks", 5),
];
const MAX_LINES: usize = 600;
const MAX_WIDTH: usize = 200;
const ERROR_TEXT: [&str; 4] = [
    ".to_string().contains(",
    ".to_string().starts_with(",
    ".to_string().ends_with(",
    ".to_string() == \"",
];

#[derive(Debug, Default)]
pub struct Seen {
    pub files: usize,
    pub crates: usize,
    pub problems: Vec<String>,
}

fn layer(name: &str) -> Option<u8> {
    LAYERS.iter().find(|(n, _)| *n == name).map(|(_, level)| *level)
}

pub fn check(root: &Path) -> io::Result<Seen> {
    let mut seen = Seen::default();
    for entry in fs::read_dir(root.join("crates"))? {
        let folder = entry?.path();
        let name = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        seen.crates += 1;
        manifest(
            &name,
            &fs::read_to_string(folder.join("Cargo.toml"))?,
            &mut seen.problems,
        );
        walk(&folder, root, &mut seen)?;
    }
    if seen.files == 0 {
        seen.problems.push("一個檔都沒看到，當作不通過".into());
    }
    Ok(seen)
}

fn manifest(name: &str, text: &str, problems: &mut Vec<String>) {
    let Some(mine) = layer(name) else {
        problems.push(format!(
            "{name}：沒有登記在哪一層 → 在 crates/checks/src/guard.rs 的 LAYERS 加一筆"
        ));
        return;
    };
    if !text.replace([' ', '\r'], "").contains("[lints]\nworkspace=true") {
        problems.push(format!(
            "{name}：沒有套用共同規則 → 在 Cargo.toml 加 [lints] workspace = true"
        ));
    }
    let mut in_dependencies = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_dependencies = line.ends_with("dependencies]");
        } else if in_dependencies {
            let other = line.split(['.', '=', ' ']).next().unwrap_or_default();
            if layer(other).is_some_and(|theirs| theirs >= mine) {
                problems.push(format!(
                    "{name} 不可以用 {other} → 共用的東西往下放，或由 web 把兩邊接起來"
                ));
            }
        }
    }
}

fn walk(folder: &Path, root: &Path, seen: &mut Seen) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(&path, root, seen)?;
        } else if path
            .extension()
            .is_some_and(|x| ["rs", "js", "css", "html"].iter().any(|k| x == *k))
        {
            seen.files += 1;
            let shown = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            source(&shown, &fs::read_to_string(&path)?, &mut seen.problems);
        }
    }
    Ok(())
}

fn source(name: &str, text: &str, problems: &mut Vec<String>) {
    let count = text.lines().count();
    if count > MAX_LINES {
        problems.push(format!("{name}：有 {count} 行，上限 {MAX_LINES} → 照功能拆檔"));
    }
    for (number, line) in (1..).zip(text.lines()) {
        if line.chars().count() > MAX_WIDTH {
            problems.push(format!("{name}:{number}：超過 {MAX_WIDTH} 字 → 換行"));
        }
        if name.ends_with(".js") && !name.ends_with("/base.js") && line.contains(".replaceChildren(") {
            problems.push(format!(
                "{name}:{number}：會把 false、null 印到畫面上 → 改用 base.js 的 fill()"
            ));
        }
        let quoted = name.ends_with("checks/src/guard.rs"); // 規則本身要寫出這幾個字
        if !quoted && ERROR_TEXT.iter().any(|bad| line.contains(bad)) {
            problems.push(format!(
                "{name}:{number}：拿文字內容做判斷 → 改用錯誤的類別（enum）分辨"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINTS: &str = "[lints]\nworkspace = true\n[dependencies]\n";

    fn blocked_manifest(name: &str, text: &str) -> usize {
        let mut problems = Vec::new();
        manifest(name, text, &mut problems);
        problems.len()
    }

    fn blocked_source(text: &str) -> usize {
        let mut problems = Vec::new();
        source("a.rs", text, &mut problems);
        problems.len()
    }

    #[test]
    fn lower_layers_cannot_use_upper_or_same_layer() {
        assert_eq!(blocked_manifest("store", &format!("{LINTS}web.workspace = true\n")), 1);
        assert_eq!(
            blocked_manifest("search", &format!("{LINTS}report = {{ path = \"../report\" }}\n")),
            1
        );
        let hidden = "[lints]\nworkspace = true\n[target.'cfg(windows)'.dependencies]\nweb.workspace = true\n";
        assert_eq!(blocked_manifest("store", hidden), 1);
        assert_eq!(
            blocked_manifest("web", &format!("{LINTS}store.workspace = true\nserde = \"1\"\n")),
            0
        );
    }

    #[test]
    fn unregistered_crate_or_missing_rules_is_blocked() {
        assert_eq!(blocked_manifest("newthing", LINTS), 1);
        assert_eq!(blocked_manifest("store", "[dependencies]\n"), 1);
    }

    #[test]
    fn long_files_long_lines_and_error_text_are_blocked() {
        assert_eq!(blocked_source(&"x\n".repeat(601)), 1);
        assert_eq!(blocked_source(&"字".repeat(201)), 1);
        assert_eq!(blocked_source("if error.to_string().contains(\"busy\") {}"), 1);
        assert_eq!(blocked_source(&"x\n".repeat(600)), 0);
        let mut problems = Vec::new();
        source("static/a.js", "main.replaceChildren(a && b)", &mut problems);
        assert_eq!(problems.len(), 1);
    }

    #[test]
    fn seeing_nothing_is_a_failure() {
        let empty = tempfile::tempdir().unwrap();
        fs::create_dir(empty.path().join("crates")).unwrap();
        assert_eq!(check(empty.path()).unwrap().problems.len(), 1);
    }
}
