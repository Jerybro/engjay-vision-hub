#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "測試裡出錯就該停")]

use chrono_tz::Asia::Taipei;
use model::{Status, Verdict};
use search::{Query, parse};
use store::Filter;

const NOW: i64 = 1_798_171_200; // 2026-12-25（週五）12:00 台北
const TODAY: i64 = NOW - 12 * 3600;
const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

fn ask(text: &str) -> Query {
    let channels = ["原料倉庫", "裝卸碼頭", "一號產線", "周界", "仓库北側", "3"].map(String::from);
    parse(text, NOW, Taipei, &channels)
}

fn filter(text: &str) -> Filter {
    ask(text).filter
}

#[test]
fn a_whole_sentence() {
    let f = filter("昨天晚上原料倉庫沒戴安全帽，還沒處理的");
    assert_eq!(
        (f.start, f.end, f.hours),
        (Some(TODAY - DAY), Some(TODAY), Some((18, 24)))
    );
    assert_eq!(
        (f.channels, f.statuses, f.words),
        (vec!["原料倉庫".to_owned()], vec![Status::Open], vec![])
    );
    assert_eq!(f.kinds, ["SafetyHelmetAlarm", "SafetyHelmetDetectionAlarm"]);
}

#[test]
fn day_words() {
    for (text, start, end) in [
        ("今天", TODAY, TODAY + DAY),
        ("前天", TODAY - 2 * DAY, TODAY - DAY),
        ("本週", TODAY - 4 * DAY, TODAY + 3 * DAY),
        ("上周", TODAY - 11 * DAY, TODAY - 4 * DAY),
        ("上個月", TODAY - 54 * DAY, TODAY - 24 * DAY),
        ("最近兩小時", NOW - 2 * HOUR, NOW + 1),
        ("过去3天", NOW - 3 * DAY, NOW + 1),
        ("半小時內", NOW - HOUR / 2, NOW + 1),
        ("最近十二個小時", NOW - 12 * HOUR, NOW + 1),
        ("12/24", TODAY - DAY, TODAY),
        ("12月24日", TODAY - DAY, TODAY),
        ("2026-12-24", TODAY - DAY, TODAY),
        ("12/26", TODAY - 364 * DAY, TODAY - 363 * DAY),
    ] {
        let f = filter(text);
        assert_eq!((f.start, f.end), (Some(start), Some(end)), "{text}");
        assert!(f.words.is_empty() && f.hours.is_none(), "{text} 多出 {:?}", f.words);
    }
}

#[test]
fn clock_words() {
    for (text, hours) in [
        ("下午3點到5點", (15, 17)),
        ("晚上8點到10點", (20, 22)),
        ("晚上10點到2點", (22, 2)),
        ("22點到6點", (22, 6)),
        ("晚上12點到凌晨3點", (0, 3)),
        ("早上8點到下午5點", (8, 17)),
        ("晚上八點", (20, 21)),
        ("九點以後", (9, 24)),
        ("下午兩點以前", (0, 14)),
        ("半夜", (0, 6)),
        ("夜間", (18, 6)),
        ("8點半到10點", (8, 10)),
        ("中午12點到1點", (12, 13)),
    ] {
        let f = filter(text);
        assert_eq!((f.hours, f.words.len()), (Some(hours), 0), "{text} → {:?}", f.words);
    }
}

#[test]
fn one_night_runs_into_the_next_morning() {
    let f = filter("昨天晚上10點到凌晨2點");
    assert_eq!(
        (f.start, f.end, f.hours),
        (Some(TODAY - 2 * HOUR), Some(TODAY + 2 * HOUR), None)
    );
    assert_eq!(filter("昨晚").hours, Some((18, 24)));
}

#[test]
fn impossible_times_are_reported_not_applied() {
    for text in ["2/30", "2026/13/1", "25點到30點", "最近0天"] {
        let got = ask(text);
        assert!(
            got.understood.iter().any(|n| n.contains("沒有套用")),
            "{text}: {:?}",
            got.understood
        );
        assert_eq!(got.filter, Filter::default(), "{text}");
    }
}

#[test]
fn serial_numbers_are_not_dates() {
    for text in ["B1-2", "1-2", "A3/4"] {
        assert_eq!(filter(text).start, None, "{text}");
        assert_eq!(filter(text).words, [text]);
    }
}

#[test]
fn simplified_input_and_names() {
    assert_eq!(filter("仓库北侧误报").channels, ["仓库北側"]);
    assert_eq!(filter("仓库北侧误报").statuses, [Status::FalseAlarm]);
    assert_eq!(filter("周界").channels, ["周界"]);
}

#[test]
fn several_values_and_leftovers() {
    let f = filter("碼頭或裝卸碼頭和一號產線 ai不同意 穿紅色衣服");
    assert_eq!(f.channels.len(), 2);
    assert_eq!(
        (f.verdicts, f.words),
        (
            vec![Verdict::Rejected],
            vec!["碼頭或".to_owned(), "穿紅色衣服".to_owned()]
        )
    );
}

#[test]
fn nothing_means_everything_and_odd_input_is_safe() {
    assert_eq!(filter("  請問有哪些警報？"), Filter::default());
    for text in [
        "最近9999個月",
        "十十十點",
        "零月零日",
        "😀%_'\\",
        "9999/12/31",
        "99999999999天內",
    ] {
        ask(text);
    }
}
