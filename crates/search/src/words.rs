//! 攝影機、狀態、類型的說法，以及剩下的關鍵字。

use std::collections::BTreeMap;
use std::sync::LazyLock;

use model::kinds::KINDS;
use model::{Status, Verdict};
use regex::Regex;

use crate::Reader;

/// 語音輸入常混簡體。只轉搜尋會用到、而且不會和繁體字撞的字。
const SIMPLE: &str = "没仓库产线烟误报处时个点过区门检车间电话机鼠数亲带灾设备复审实关认为码头锅炉厂办楼层侧东现场闯这";
const FULL: &str = "沒倉庫產線煙誤報處時個點過區門檢車間電話機鼠數親帶災設備複審實關認為碼頭鍋爐廠辦樓層側東現場闖這";

const STATUSES: [(&str, Status); 9] = [
    ("還沒處理", Status::Open),
    ("尚未處理", Status::Open),
    ("未處理", Status::Open),
    ("沒處理", Status::Open),
    ("待處理", Status::Open),
    ("誤報", Status::FalseAlarm),
    ("屬實", Status::Confirmed),
    ("已確認", Status::Confirmed),
    ("不關注", Status::Ignored),
];
const VERDICTS: [(&str, Verdict); 9] = [
    ("AI 不同意", Verdict::Rejected),
    ("AI不同意", Verdict::Rejected),
    ("複核不同意", Verdict::Rejected),
    ("AI 同意", Verdict::Supported),
    ("AI同意", Verdict::Supported),
    ("複核同意", Verdict::Supported),
    ("複核看不出來", Verdict::Unsure),
    ("複核失敗", Verdict::Failed),
    ("未複核", Verdict::None),
];

/// 只是語氣、不影響條件的字。
static FILLER: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        "幫我|請問|我想|我要|看一下|找一下|查一下|顯示|列出|有沒有|有哪些|哪些|所有的?|全部的?|發生|出現|警報|事件\
         |紀錄|記錄|攝影機|鏡頭|的時候|之間|裡面|附近|還有|以及|並且|而且|[的在有和與是了嗎呢吧啊,，。．.、？?！!；;：:「」\\s]",
    )
});

#[expect(clippy::expect_used, reason = "樣式都是寫死的，測試會全部跑過；寫錯時測試就會失敗")]
pub fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("搜尋樣式寫錯")
}

pub fn traditional(text: &str) -> String {
    let swap = |c| {
        SIMPLE
            .chars()
            .zip(FULL.chars())
            .find(|(s, _)| *s == c)
            .map_or(c, |(_, full)| full)
    };
    text.chars().map(swap).collect::<String>().replace("ai", "AI")
}

type Table<T> = BTreeMap<String, Vec<T>>;

fn table<T, W: Into<String>>(rows: impl IntoIterator<Item = (W, T)>) -> Table<T> {
    let mut all = Table::new();
    for (word, value) in rows {
        all.entry(word.into()).or_insert_with(Vec::new).push(value);
    }
    all
}

impl Reader {
    /// 同一類的詞可以有好幾個（倉庫、碼頭），長的先比。
    fn pick<T: Clone + PartialEq>(&mut self, table: &Table<T>, label: &str) -> Vec<T> {
        let mut words: Vec<&String> = table.keys().collect();
        words.sort_by_key(|w| std::cmp::Reverse(w.chars().count()));
        let (mut values, mut named) = (Vec::new(), Vec::new());
        for word in words {
            while let Some(at) = self.rest.find(word.as_str()) {
                self.rest.replace_range(at..at + word.len(), " ");
                for value in table.get(word).into_iter().flatten() {
                    if !values.contains(value) {
                        values.push(value.clone());
                    }
                }
                if !named.contains(word) {
                    named.push(word.clone());
                }
            }
        }
        if !named.is_empty() {
            self.notes.push(format!("{label}：{}", named.join("、")));
        }
        values
    }

    pub fn channels(&mut self, names: &[String]) {
        let long_enough = names.iter().filter(|n| n.trim().chars().count() > 1);
        self.filter.channels = self.pick(
            &table(long_enough.map(|n| (traditional(n.trim()), n.clone()))),
            "攝影機",
        );
    }

    pub fn choices(&mut self) {
        self.filter.verdicts = self.pick(&table(VERDICTS), "AI 複核");
        self.filter.statuses = self.pick(&table(STATUSES), "狀態");
        let kinds = KINDS.iter().flat_map(|k| {
            std::iter::once(k.name)
                .chain(k.words.iter().copied())
                .map(|word| (word, k.code.to_owned()))
        });
        self.filter.kinds = self.pick(&table(kinds), "類型");
    }

    pub fn leftovers(&mut self) {
        let rest = FILLER.replace_all(&self.rest, " ").into_owned();
        for word in rest.split_whitespace().map(str::to_owned) {
            if !self.filter.words.contains(&word) {
                self.filter.words.push(word);
            }
        }
        if !self.filter.words.is_empty() {
            self.notes.push(format!("文字包含：{}", self.filter.words.join("、")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplified_table_lines_up() {
        assert_eq!(SIMPLE.chars().count(), FULL.chars().count());
        assert_eq!(traditional("仓库误报"), "倉庫誤報");
    }
}
