use super::Splitter;
use crate::SPLIT_MAX;

/// 整段一次交，再结束。
fn whole(text: &str) -> Vec<String> {
    let mut splitter = Splitter::default();
    let mut out = splitter.push(text);
    out.extend(splitter.finish());
    out
}

/// 每次交 `size` 个字，再结束。
fn by(text: &str, size: usize) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut splitter = Splitter::default();
    let mut out = Vec::new();
    for piece in chars.chunks(size) {
        out.extend(splitter.push(&piece.iter().collect::<String>()));
    }
    out.extend(splitter.finish());
    out
}

/// 这些例子一个字一个字来、三个字三个字来、七个字七个字来，和整段一次来，切出来的句子相同，并且是 `expected`。
fn same(text: &str, expected: &[&str]) {
    let got = whole(text);
    assert_eq!(got, expected, "整段：{text:?}");
    for size in [1, 2, 3, 7] {
        assert_eq!(by(text, size), expected, "每次 {size} 个字：{text:?}");
    }
}

#[test]
fn chinese_and_english_full_stops() {
    same(
        "今天晴天。适合出门！要带伞吗？",
        &["今天晴天。", "适合出门！", "要带伞吗？"],
    );
    same(
        "Hello world. How are you? Fine! 3.14 is pi, e.g.this stays.",
        &[
            "Hello world.",
            "How are you?",
            "Fine!",
            "3.14 is pi, e.g.this stays.",
        ],
    );
    // 换行也是句末；空行不算一句。
    same("第一行\n\n第二行", &["第一行", "第二行"]);
}

#[test]
fn a_run_of_marks_and_closing_quotes_is_one_cut() {
    same(
        "他说：“好。”然后走了。真的？！太好了…… 嗯",
        &["他说：“好。”", "然后走了。", "真的？！", "太好了……", "嗯"],
    );
    same("Wait... Really?! OK.", &["Wait...", "Really?!", "OK."]);
    // 一串的最后是半角的「!」：要看到它后面的空白才知道它算这一串的。
    same("真的吗？! 是的", &["真的吗？!", "是的"]);
}

#[test]
fn a_code_block_is_not_cut_until_it_closes() {
    same(
        "看代码：\n```rust\nlet a = 1。\nlet b = 2. 好\n```\n好了。",
        &[
            "看代码：",
            "```rust\nlet a = 1。\nlet b = 2. 好\n```",
            "好了。",
        ],
    );
    // 四个反引号开的，三个反引号合不上。
    same(
        "````\n一。\n```\n二。\n````\n完。",
        &["````\n一。\n```\n二。\n````", "完。"],
    );
    // 一轮结束时没合上的整段交出去。
    same("```\n一。二。", &["```\n一。二。"]);
}

#[test]
fn table_rows_are_not_cut() {
    same(
        "如下：\n| 甲 | 乙 |\n| 一。 | 二. 三 |\n结束了。",
        &["如下：", "| 甲 | 乙 |\n| 一。 | 二. 三 |\n结束了。"],
    );
}

#[test]
fn a_cut_in_the_middle_of_a_line_does_not_make_the_rest_a_table() {
    same("好。| 甲 |。尾巴", &["好。", "| 甲 |。", "尾巴"]);
    same("好。```不是围栏。尾巴", &["好。", "```不是围栏。", "尾巴"]);
}

#[test]
fn emoji_and_chinese_are_counted_by_character() {
    same("好😀。下一句😀！最后", &["好😀。", "下一句😀！", "最后"]);
}

#[test]
fn the_last_mark_waits_for_the_next_character() {
    let mut splitter = Splitter::default();
    assert!(splitter.push("你好。").is_empty());
    assert!(splitter.push("」").is_empty());
    assert_eq!(splitter.push("再"), ["你好。」"]);
    assert!(splitter.push("见.").is_empty());
    assert_eq!(splitter.finish(), ["再见."]);
    assert_eq!(splitter.held(), 0);
}

#[test]
fn ten_thousand_characters_without_a_full_stop_stay_under_the_cap() {
    let mut splitter = Splitter::default();
    let mut out = Vec::new();
    let mut most = 0;
    for _ in 0..10_000 {
        out.extend(splitter.push("啊"));
        most = most.max(splitter.held());
    }
    assert!(most <= SPLIT_MAX, "{most}");
    out.extend(splitter.finish());
    assert!(out.iter().all(|s| s.chars().count() <= SPLIT_MAX));
    assert_eq!(out.iter().map(|s| s.chars().count()).sum::<usize>(), 10_000);
    // 一次交一大段也一样。
    let big: String = "啊".repeat(10_000);
    let mut splitter = Splitter::default();
    let out = splitter.push(&big);
    assert!(splitter.held() <= SPLIT_MAX);
    assert!(out.iter().all(|s| s.chars().count() <= SPLIT_MAX));
}

#[test]
fn an_unclosed_code_block_over_the_cap_keeps_its_fence() {
    let mut splitter = Splitter::default();
    let mut out = splitter.push("```\n");
    out.extend(splitter.push(&"码。".repeat(SPLIT_MAX)));
    assert!(splitter.held() <= SPLIT_MAX);
    // 合上以后的句子照常切；围栏里的「。」没有切。
    out.extend(splitter.push("\n```\n完。"));
    out.extend(splitter.finish());
    assert_eq!(out.last().map(String::as_str), Some("完。"));
    assert!(out.iter().all(|s| s != "码。"));
}
