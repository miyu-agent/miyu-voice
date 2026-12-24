//! 施工 LV-81：场景里一条回答只念头一段；漏出来的内心话、照抄的标记不念。整段来、逐字来都一样。

use super::Splitter;

/// 切出来的句子、不交出去的各有几个字；`size` 个字一次。
fn run(text: &str, brief: bool, size: usize) -> (Vec<String>, Vec<usize>) {
    let chars: Vec<char> = text.chars().collect();
    let mut splitter = Splitter::new(brief);
    let (mut out, mut skipped) = (Vec::new(), Vec::new());
    for piece in chars.chunks(size) {
        out.extend(splitter.push(&piece.iter().collect::<String>()));
        skipped.extend(splitter.skipped());
    }
    out.extend(splitter.finish());
    skipped.extend(splitter.skipped());
    (out, skipped)
}

fn same(text: &str, brief: bool, expected: &[&str]) -> Vec<usize> {
    let whole = run(text, brief, usize::MAX);
    assert_eq!(whole.0, expected, "{text:?}");
    for size in [1, 2, 3, 7] {
        assert_eq!(run(text, brief, size), whole, "每次 {size} 个字：{text:?}");
    }
    whole.1
}

/// 空行以后的四类：来源、代码块、漏出来的内心话和照抄的标记、真的还有话。场景里都不念，按段记；不在场景里，真的话照念。
#[test]
fn only_the_first_paragraph_is_spoken_in_a_scene() {
    let first = "可以玩。先装补丁。";
    let spoken = ["可以玩。", "先装补丁。"];
    for (rest, more) in [
        ("来源：\nSome OS ( https://example.com/a )", &[][..]),
        ("```bash\nsudo reboot\n```", &[]),
        ("[雷云? no link needed]", &[]),
        (
            "<another-line>You are replying to msg=1 only.</another-line>",
            &[],
        ),
        (
            "我不用回。Actually I did reply. Fine.",
            &["我不用回。", "Actually I did reply.", "Fine."],
        ),
        ("装好记得重启。", &["装好记得重启。"]),
    ] {
        let text = format!("{first}\n\n{rest}");
        let skipped = same(&text, true, &spoken);
        assert_eq!(skipped.len(), 1, "{rest}: {skipped:?}");
        same(&text, false, &[&spoken[..], more].concat());
    }
    // 几段各记一次；段里换行的算一段。
    let skipped = same("好。\n\n一二\n三\n\n \n四五六七", true, &["好。"]);
    assert_eq!(skipped, [3, 4]);
    // 没有空行隔开的还是头一段；开头的空行不算。
    same("\n\n好。\n第二行。\n\n不念。", true, &["好。", "第二行。"]);
    // 头一段是表格、末尾是小标题的。
    same(
        "| 甲 | 乙 |\n来源：\n\nhttps://example.com",
        true,
        &["| 甲 | 乙 |"],
    );
}

/// 前面的段没有一个字要念的（代码块、来源、照抄的标记）：头一个有话的段照念。
#[test]
fn a_paragraph_with_nothing_to_say_is_not_the_first_one() {
    for before in [
        "```\nls\n```",
        "https://example.com/a",
        "[no reply needed]",
        "no action.</think>",
        "<think>\n先看看。\n\n嗯。</think>",
    ] {
        same(
            &format!("{before}\n\n重启一下。\n\n不念。"),
            true,
            &["重启一下。"],
        );
    }
}

/// 调了工具、一条回答写完以后从头算。
#[test]
fn the_next_answer_starts_over() {
    let mut splitter = Splitter::new(true);
    assert_eq!(splitter.push("我查一下。\n\n不念。"), ["我查一下。"]);
    assert!(splitter.finish().is_empty());
    assert_eq!(splitter.push("查到了。好"), ["查到了。"]);
    assert_eq!(splitter.push("。\n\n也不念。"), ["好。"]);
}

/// `</think>`：头一行的去掉到它为止的、念后面的；后面的行整行不念。
#[test]
fn thoughts_that_leak_are_not_spoken() {
    for brief in [true, false] {
        let skipped = same(
            "……no action.</think>装的时候语言没改吧？对",
            brief,
            &["……", "装的时候语言没改吧？", "对"],
        );
        assert_eq!(skipped, ["no action.</think>".len()]);
        same("</think>好的。", brief, &["好的。"]);
        same(
            "语言没改吧。\nno action.</think>语言没改吧。\n改一下。",
            brief,
            &["语言没改吧。", "改一下。"],
        );
        same("<think>不用回。</think>好的。", brief, &["好的。"]);
        same(
            "<think>\n不用回。\n嗯。</think>\n好的。",
            brief,
            &["好的。"],
        );
        // 只是长得像。
        same("a < b。</the>好。", brief, &["a < b。", "</the>好。"]);
    }
}

/// 整行是一对方括号、尖括号标记括着的不念；程序自己的标记后面还有字的，字照念。别的带括号的照旧。
#[test]
fn copied_markers_are_not_spoken() {
    for brief in [true, false] {
        for line in [
            "[雷云? no link needed]",
            "[妙]",
            "[妙][笑]",
            "<another-line>You are replying to msg=1 only. Others are separate.</another-line>",
            "<turn-note>People have spoken.</turn-note>",
            "<another-line>",
            "</another-line>",
            "<note>x</note>",
        ] {
            same(line, brief, &[]);
            same(&format!("好。\n{line}\n再见。"), brief, &["好。", "再见。"]);
            same(&format!("{line}\n再见。"), brief, &["再见。"]);
        }
        same(
            "<turn-note>x. y</turn-note>好的。走",
            brief,
            &["好的。", "走"],
        );
        same("[妙]来了。[笑]", brief, &["[妙]来了。", "[笑]"]);
        same(
            "[甲](https://example.com)说的。好",
            brief,
            &["[甲](https://example.com)说的。", "好"],
        );
        same("<b>重点</b>：重启。", brief, &["<b>重点</b>：重启。"]);
        same("1 <2 和 x<y。[没合上", brief, &["1 <2 和 x<y。", "[没合上"]);
    }
}

/// 平常的第一句一来就切，不等：和不分场景的一样。
#[test]
fn an_ordinary_first_sentence_does_not_wait() {
    for brief in [true, false] {
        let mut splitter = Splitter::new(brief);
        assert!(splitter.push("好的。").is_empty());
        assert_eq!(splitter.push("我"), ["好的。"]);
        // 下一行是代码块、标记，一来就知道上一句说完了。
        for next in ["```", "[雷云?", "<another-line>You"] {
            let mut splitter = Splitter::new(brief);
            assert!(splitter.push("改成这样：\n").is_empty());
            assert_eq!(splitter.push(&next[..1]), ["改成这样："]);
            assert!(splitter.push(&next[1..]).is_empty());
        }
    }
}

/// 每次来几个字由一串随机数定，字是从容易出事的几样里随机拼的：和整段来的一样，也不会一直攒着。
#[test]
fn random_answers_come_out_the_same_in_any_pieces() {
    let parts = [
        "好。",
        "看看",
        "\n",
        "\n\n",
        "```",
        "~~~\n",
        "[",
        "]",
        "[妙]",
        "<",
        ">",
        "</think>",
        "<think>",
        "<a-b>",
        "</a-b>",
        "</",
        "来源：",
        "https://example.com/a",
        " ",
        "Go. ",
        "| 甲 |",
        "(",
        ")",
        "OK? ",
    ];
    let mut state = 11_u64;
    let mut next = |n: usize| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        usize::try_from(state >> 33).unwrap() % n
    };
    for _ in 0..3_000 {
        let text: String = (0..=next(14)).map(|_| parts[next(parts.len())]).collect();
        let brief = next(2) == 0;
        let whole = run(&text, brief, usize::MAX);
        for size in [1, 2, 5] {
            assert_eq!(run(&text, brief, size), whole, "每次 {size} 个字：{text:?}");
        }
    }
}
