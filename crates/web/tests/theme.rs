//! 介面是藍色系：畫面檔裡不能再出現綠色。
#![allow(clippy::unwrap_used, reason = "測試裡出錯就該停")]

/// 綠色：綠最強，而且比紅、藍都明顯高。
fn green(red: i32, green: i32, blue: i32) -> bool {
    green > red + 6 && green > blue + 6
}

fn hex(text: &str) -> Option<(i32, i32, i32)> {
    let digits = text.get(..6)?;
    let value = i32::from_str_radix(digits, 16).ok()?;
    Some((value >> 16, value >> 8 & 255, value & 255))
}

fn rgb(text: &str) -> Option<(i32, i32, i32)> {
    let mut parts = text.split(',').map(|p| p.trim().parse().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

#[test]
fn no_green_in_the_interface() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/static");
    let mut found = Vec::new();
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let colours = text.split('#').skip(1).filter_map(hex);
        let colours = colours.chain(text.split("rgba(").skip(1).filter_map(rgb));
        for (r, g, b) in colours.filter(|c| green(c.0, c.1, c.2)) {
            found.push(format!("{} rgb({r}, {g}, {b})", path.display()));
        }
    }
    assert!(found.is_empty(), "這些是綠色，請改用藍色系：{found:#?}");
}
