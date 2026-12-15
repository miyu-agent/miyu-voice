//! 禁词的比法：例子抄自直播仓库筛子的测试（`live-sieve/src/text/tests.rs` 的 `words_match_by_containing_ignoring_case_and_skip_empty_ones`、
//! `tests/chats.rs` 的 `rule3_banned_chat_is_dropped_ignoring_case`、`rule3_empty_banned_words_hit_nothing`），结果要和筛子一样。

use super::Banned;

fn words(list: &[&str]) -> Banned {
    Banned::new(&list.iter().map(|w| (*w).to_string()).collect::<Vec<_>>())
}

#[test]
fn words_match_by_containing_ignoring_case_and_skip_empty_ones() {
    let banned = words(&["", "  ", "BadWord", "坏词"]);
    assert_eq!(banned.len(), 2);
    assert_eq!(banned.hit("this has a badword in it"), Some(0));
    assert_eq!(banned.hit("带坏词的😀"), Some(1));
    assert_eq!(banned.hit("干净的话"), None);
    assert_eq!(banned.hit(""), None, "空的词不能什么都命中");
    assert_eq!(words(&[""]).hit("随便什么"), None);
    let names = words(&["小助", "Helper"]);
    assert!(names.hit("HELPER你好").is_some());
    assert!(names.hit("小助在吗").is_some());
}

#[test]
fn chats_from_the_sieve_tests() {
    let banned = words(&["BadWord", "坏词"]);
    assert!(banned.hit("this is BADWORD here").is_some());
    assert!(banned.hit("有坏词😀").is_some());
    assert!(banned.hit("干净的一句").is_none());
    assert!(words(&["", "  "]).hit("随便一句").is_none());
}

/// 词两头的空白去掉；比的时候文字只转小写，不做全角半角的归一（筛子找禁词时也不做）。
#[test]
fn words_are_trimmed_and_text_is_only_lowercased() {
    let banned = words(&[" 坏词 ", "abc"]);
    assert_eq!(banned.hit("有坏词"), Some(0));
    assert_eq!(banned.hit("ABC"), Some(1));
    assert_eq!(banned.hit("ＡＢＣ"), None);
    assert!(Banned::default().is_empty());
    assert_eq!(Banned::default().hit("随便"), None);
}
