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

/// 施工 LV-72：来源行不交出去，紧挨着的小标题跟着不交；标题里带「?」「!」「.」的整行认，不会先切出半个标题。
#[test]
fn source_lines_and_their_label_are_left_out() {
    let sources = [
        "Some OS 18.2 Has Landed ( https://example.com/2026/some-os-18.2 )",
        "Are We There Yet? ( https://example.com/?search=a )",
        "It Works! Really. Try It ( https://example.org/x.html )",
        "- 某某发行版发布（https://example.com/a）",
        "**[某某官网](https://example.com/zh)**",
        "https://example.com/bare",
        "One ( https://example.com/a )、Two? ( https://example.org/b )",
    ];
    for source in sources {
        same(
            &format!("可以玩。先装这个。\n\n{source}"),
            &["可以玩。", "先装这个。"],
        );
        same(&format!("可以玩。\n\n{source}\n{source}\n"), &["可以玩。"]);
        // 没有空行隔开、直接另起一行的也认。
        same(&format!("可以玩。\n{source}"), &["可以玩。"]);
        // 小标题跟着不念，中间隔着空行也算。
        same(&format!("可以玩。\n来源：\n{source}"), &["可以玩。"]);
        same(
            &format!("Fine. Go.\n\n## Sources\n\n{source}\n"),
            &["Fine.", "Go."],
        );
        // 后面还有正文的照常交。
        same(
            &format!("可以玩。\n\n{source}\n\n还有一点。\n"),
            &["可以玩。", "还有一点。"],
        );
        // 小标题打头、整段都是来源：什么都不交。
        same(&format!("参考链接：\n{source}"), &[]);
        if !source.starts_with("It Works!") {
            same(&format!("{source}\n{source}"), &[]);
        }
    }
    // 认不全的一种：整段都是来源、头一行的标题里不止一个「!」「?」：头一行边来边切，前半截已经交出去了。
    same(
        "It Works! Really. Try It ( https://example.org/x.html )",
        &["It Works!", "Really."],
    );
    // 接在正文同一行后面的：正文照念，这一截只有链接，不交。
    same(
        "可以玩。Are We There Yet? ( https://example.com/a )",
        &["可以玩。"],
    );
}

#[test]
fn lines_that_only_look_like_sources_are_still_cut() {
    same(
        "好。\n公告在这（https://example.com/a），记得看。下一句",
        &[
            "好。",
            "公告在这（https://example.com/a），记得看。",
            "下一句",
        ],
    );
    same(
        "真的? (我查过) 是的。\n真的! (https://example.com/a) 你看",
        &[
            "真的?",
            "(我查过) 是的。",
            "真的!",
            "(https://example.com/a) 你看",
        ],
    );
    same(
        "好。\n来源：\n我也不知道。\n来源：",
        &["好。", "来源：", "我也不知道。", "来源："],
    );
    same("好。\n看着办 ( http", &["好。", "看着办 ( http"]);
    same("Really? ( ht", &["Really?", "( ht"]);
    // 围栏里的来源行是代码，不动。
    same(
        "看：\n```\nTitle ( https://example.com/a )\n```\n好了。",
        &[
            "看：",
            "```\nTitle ( https://example.com/a )\n```",
            "好了。",
        ],
    );
}

/// 每次来几个字由一串随机数定：切出来的、不交出去的和整段来的相同。
#[test]
fn random_pieces_give_the_same_sentences_and_skips() {
    let text = "可以玩，不过要装补丁。Try it! OK? 3.14。\n第二行也有话。真的？！\n\n来源：\n\n\
                - Are We There Yet? ( https://example.com/?a=b )\n\
                It Works! ( https://example.org/x_(y) )。\n\n| 甲 | 乙 |\n\
                [某某](https://example.com)、[别的](https://example.org)\n\
                最后一句（完）。Title? (https://example.com/z)";
    let run = |sizes: &mut dyn FnMut() -> usize| {
        let chars: Vec<char> = text.chars().collect();
        let mut splitter = Splitter::default();
        let (mut out, mut skipped, mut from) = (Vec::new(), Vec::new(), 0);
        while from < chars.len() {
            let to = (from + sizes()).min(chars.len());
            out.extend(splitter.push(&chars[from..to].iter().collect::<String>()));
            skipped.extend(splitter.skipped());
            from = to;
        }
        out.extend(splitter.finish());
        skipped.extend(splitter.skipped());
        (out, skipped)
    };
    let whole = run(&mut || usize::MAX / 2);
    assert_eq!(
        whole.0,
        [
            "可以玩，不过要装补丁。",
            "Try it!",
            "OK?",
            "3.14。",
            "第二行也有话。",
            "真的？！",
            "| 甲 | 乙 |",
            "最后一句（完）。",
        ]
    );
    assert_eq!(
        whole.1.len(),
        5,
        "小标题、两条来源、链接的一行、同一行后面的"
    );
    let mut state = 7_u64;
    for _ in 0..500 {
        let got = run(&mut || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            usize::try_from(state >> 60).unwrap() + 1
        });
        assert_eq!(got, whole);
    }
}

/// 头一行不等：句末标点后面又来了字就切；后面的行等整行。半角标点加空白的多等一个字（可能是括着的网址）。
#[test]
fn the_first_line_is_cut_as_it_comes_and_later_lines_when_they_end() {
    let mut splitter = Splitter::default();
    assert!(splitter.push("好的。").is_empty());
    assert_eq!(splitter.push("我"), ["好的。"]);
    assert!(splitter.push("来说! ").is_empty());
    assert_eq!(splitter.push("嗯"), ["我来说!"]);
    assert_eq!(splitter.push("。\n第二"), ["嗯。"]);
    assert!(splitter.push("行。还有。").is_empty());
    assert_eq!(splitter.push("\n尾"), ["第二行。", "还有。"]);
    assert_eq!(splitter.finish(), ["尾"]);
    // 开始用工具、一轮结束以后从头算：又是头一行。
    assert_eq!(splitter.push("查到了。在"), ["查到了。"]);
}
