//! 施工 LV-72：真实写法的回答（正文，空一行，几行「标题 ( 网址 )」）整段来、逐字来、三个字三个字来，交去合成的只有正文；正
//! 文第一句开始合成的时刻不变。

use super::stage::{Call, Stage, named_config};
use crate::{Entry, RoundState, Thought};

/// 回答照每次 `size` 个字、隔 10 毫秒一次写出来，写完就结束。交回交去合成的（时刻、字）和记了几条 `Unspeakable`、这一轮怎么
/// 收尾的。
fn answer(reply: &str, size: usize) -> (Vec<(u64, String)>, usize, Vec<RoundState>) {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，这个能玩吗");
    let round = stage.round();
    let mut at = 2_000;
    stage.think(at, Thought::Started { round });
    let chars: Vec<char> = reply.chars().collect();
    for piece in chars.chunks(size) {
        at += 10;
        let text = piece.iter().collect();
        stage.think(at, Thought::Text { round, text });
    }
    stage.think(at + 10, Thought::Ended { round });
    let spoken = stage
        .timed()
        .into_iter()
        .filter_map(|(at, call)| match call {
            Call::Synthesize { text, .. } => Some((at, text)),
            _ => None,
        })
        .collect();
    stage.synth_all(at + 100, 500);
    stage.advance(at + 20_000);
    let ended = stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|entry| match entry {
            Entry::Round { round: of, state } if *of == round && *state != RoundState::Started => {
                Some(*state)
            }
            _ => None,
        })
        .collect();
    let skipped = stage.logged(|entry| matches!(entry, Entry::Unspeakable { .. }));
    (spoken, skipped, ended)
}

const BODY: &str = "能玩，不过要先装补丁。装好以后重启一次就行。";

#[test]
fn only_the_body_of_a_reply_with_sources_is_synthesized() {
    for (sources, lines) in [
        (
            "Some OS 18.2 Has Landed ( https://example.com/some-os-18.2 )",
            1,
        ),
        ("Are We There Yet? ( https://example.com/?search=a )", 1),
        (
            "It Works! ( https://example.com/a )\nMr. Fox Is Back. ( https://example.org/b )",
            2,
        ),
        (
            "来源：\n- 某某发布 18.2（https://example.com/a）\n- **[官网](https://example.org)**",
            3,
        ),
    ] {
        for size in [usize::MAX, 1, 3] {
            let (spoken, skipped, ended) = answer(&format!("{BODY}\n\n{sources}"), size);
            let texts: Vec<&str> = spoken.iter().map(|(_, text)| text.as_str()).collect();
            assert_eq!(
                texts,
                ["能玩，不过要先装补丁。", "装好以后重启一次就行。"],
                "{sources} / {size}"
            );
            assert_eq!(skipped, lines, "{sources} / {size}");
            assert_eq!(ended, [RoundState::Ended]);
        }
    }
}

/// 逐字来：第一句第 11 个字是「。」，第 12 个字一到就交去合成（2000 + 120 毫秒）；第二句在头一行里，后面来了换行再来一个字
/// 就交。有没有来源行都一样，和施工 LV-72 以前一样（这一条在改以前的切句上也过）。
#[test]
fn the_first_sentence_starts_as_early_as_before() {
    for reply in [
        BODY.to_string(),
        format!("{BODY}\n\nAre We There Yet? ( https://example.com/a )"),
    ] {
        let (spoken, _, _) = answer(&reply, 1);
        assert_eq!(spoken[0], (2_120, "能玩，不过要先装补丁。".to_string()));
    }
    let (spoken, _, _) = answer("It runs fine. Patch it first.", 3);
    assert_eq!(spoken[0], (2_050, "It runs fine.".to_string()));
}

#[test]
fn a_reply_of_only_sources_says_nothing() {
    for size in [usize::MAX, 1, 3] {
        let (spoken, skipped, ended) = answer(
            "Are We There Yet? ( https://example.com/a )\nSome Title ( https://example.org/b )",
            size,
        );
        assert!(spoken.is_empty(), "{spoken:?}");
        assert_eq!((skipped, ended), (2, vec![RoundState::Silent]));
    }
}
