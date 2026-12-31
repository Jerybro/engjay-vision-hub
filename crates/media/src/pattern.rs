//! 示範用的影像：ffmpeg 畫的廠房色塊，有一個人和一台車在動。一看就知道不是現場。

/// seed 不同，機台的位置和動的時間點就不同。
pub fn graph(seed: u32) -> String {
    let (shelf, machine) = (60 + seed * 137 % 260, 700 + seed * 211 % 220);
    let block =
        |x: u32, y: u32, w: u32, h: u32, color: &str| format!("drawbox=x={x}:y={y}:w={w}:h={h}:c={color}:t=fill");
    let room = [
        "color=c=0xc3cbd0:size=1280x720:rate=10".to_owned(),
        block(0, 400, 1280, 320, "0x7d878c"),
        block(0, 396, 1280, 6, "0x5c666b"),
        block(shelf, 150, 300, 250, "0x54646f"),
        block(shelf + 20, 175, 260, 60, "0x8fb3a4"),
        block(shelf + 20, 255, 260, 60, "0xc9a46a"),
        block(machine, 110, 330, 290, "0x3f6f63"),
        block(machine + 40, 150, 120, 90, "0xdfe7e4"),
        block(0, 610, 1280, 10, "0xe3b94f"),
    ]
    .join(",");
    let cart = format!(
        "color=c=0xd97a35:size=150x110:rate=10,{}",
        block(18, 18, 60, 44, "0xf4e6d8")
    );
    let person = format!(
        "color=c=0x2f6fa8:size=44x130:rate=10,{}",
        block(0, 0, 44, 34, "0xf2c84b")
    );
    let start = seed * 310 % 1500;
    format!(
        "{room}[room];{cart}[cart];{person}[person];\
         [room][cart]overlay=x='mod(t*120+{start}\\,1500)-150':y=470:eval=frame[a];\
         [a][person]overlay=x='640+420*sin(t/6+{seed})':y=360:eval=frame"
    )
}
