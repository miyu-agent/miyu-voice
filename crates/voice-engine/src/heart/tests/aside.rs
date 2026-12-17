//! 施工 LV-21 甲：括号里的旁白不念。去掉以后还有要念的字的念剩下的、字幕也写剩下的；没有了的整句不合成、不念、不上字幕、
//! 不交场控，不算被禁词拿掉；一轮全是这样的和交回空回答一样（它选择不说）。先去括号，再查禁词。朗读工具交来的语音不管。

use voice_floor::{Kind, Reason, What, Written};

use super::stage::{Call, Stage, named_config};
use crate::{Clip, Entry, Msg, RoundState, Thought};

fn text(stage: &mut Stage, at: u64, round: u64, text: &str) {
    stage.think(
        at,
        Thought::Text {
            round,
            text: text.to_string(),
        },
    );
}

fn plain(stage: &mut Stage, at: u64, id: &str) {
    let written = Written {
        id: id.to_string(),
        from: "样本观众".to_string(),
        text: "随便".to_string(),
        kind: Kind::Plain,
    };
    stage.post(at, Msg::Written(written));
}

fn synthesized(stage: &Stage) -> Vec<String> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Synthesize { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

fn unsaid_calls(stage: &Stage) -> usize {
    stage
        .calls()
        .iter()
        .filter(|call| matches!(call, Call::Unsaid { .. }))
        .count()
}

fn saying(stage: &Stage) -> Vec<String> {
    stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            Entry::Saying { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// 场控记的笔和一轮怎么了（比两种回答走的是不是同一条路）。
fn floor_and_rounds(stage: &Stage) -> Vec<Entry> {
    stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter(|e| matches!(e, Entry::Floor(_) | Entry::Round { .. }))
        .cloned()
        .collect()
}

/// 一条普通文字引起的一轮，回答是 `reply`（`None` 是空回答），之后再来一条普通文字。
fn plain_round(reply: Option<&str>) -> Stage {
    let mut stage = Stage::new(named_config());
    plain(&mut stage, 1_000, "T1");
    let round = stage.round();
    stage.think(1_100, Thought::Started { round });
    if let Some(reply) = reply {
        text(&mut stage, 1_200, round, reply);
    }
    stage.think(1_300, Thought::Ended { round });
    stage.synth_all(1_400, 1_000);
    plain(&mut stage, 2_000, "T2");
    stage.advance(20_000);
    stage
}

/// 一轮只有括号旁白：不合成一个字、不播、不上字幕、不交场控；记「不说」，和空回答走同一条路。施工 LV-36 起普通文字不再
/// 翻倍（原来这里记一笔翻倍、下一条普通文字等到 9300）。
#[test]
fn a_round_of_only_asides_is_handled_like_an_empty_answer() {
    let aside = plain_round(Some("（不插话。）（这次就不插话了，先听着。）"));
    let empty = plain_round(None);
    assert!(synthesized(&aside).is_empty());
    assert!(aside.plays().is_empty());
    assert!(saying(&aside).is_empty());
    assert_eq!(aside.logged(|e| matches!(e, Entry::Aside { .. })), 2);
    assert_eq!(aside.logged(|e| matches!(e, Entry::Withheld { .. })), 0);
    assert_eq!(unsaid_calls(&aside), 0);
    assert_eq!(
        aside.logged(|e| matches!(
            e,
            Entry::Round {
                round: 1,
                state: RoundState::Silent
            }
        )),
        1
    );
    assert_eq!(
        aside.logged(
            |e| matches!(e, Entry::Floor(note) if note.what == What::Double(Reason::Plain, 8_000))
        ),
        0
    );
    // 下一条普通文字来了就开始（不翻倍，AI 还没出过声），和空回答一模一样。
    let starts: Vec<u64> = aside
        .timed()
        .into_iter()
        .filter_map(|(at, call)| matches!(call, Call::Start { .. }).then_some(at))
        .collect();
    assert_eq!(starts, [1_000, 2_000]);
    assert_eq!(floor_and_rounds(&aside), floor_and_rounds(&empty));
    let logged = format!("{:?}", aside.entries.lock().unwrap());
    assert!(!logged.contains("插话"), "{logged}");
}

/// 括号外面还有字的念剩下的，字幕也写剩下的；整句是旁白的那一句不交出去；没配上对的括号原样念。
#[test]
fn the_rest_outside_the_brackets_is_said_and_shown() {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    text(
        &mut stage,
        1_150,
        round,
        "（笑）弹幕挺热闹啊。（不插话。）这个(也就是那个)可以。他说（没说完。",
    );
    stage.think(1_160, Thought::Ended { round });
    stage.synth_all(1_200, 1_000);
    stage.advance(20_000);
    let said = ["弹幕挺热闹啊。", "这个可以。", "他说（没说完。"];
    assert_eq!(synthesized(&stage), said);
    assert_eq!(saying(&stage), said);
    assert_eq!(stage.plays().len(), 3);
    assert_eq!(
        stage.logged(|e| *e
            == Entry::Aside {
                round,
                chars: "（不插话。）".chars().count()
            }),
        1
    );
    assert_eq!(
        stage.logged(|e| matches!(
            e,
            Entry::Round {
                state: RoundState::Ended,
                ..
            }
        )),
        1
    );
    assert_eq!(unsaid_calls(&stage), 0);
}

/// 先去括号再查禁词：词只在括号里的照常念剩下的、不推 `withheld`；括号外面带词的照样拿掉。
#[test]
fn brackets_are_stripped_before_the_banned_words() {
    let mut stage = Stage::new(named_config());
    stage.at(0, Msg::Banned(vec!["样本禁词".to_string()]));
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    text(
        &mut stage,
        1_150,
        round,
        "（样本禁词）照常念。（旁白）样本禁词在外面。",
    );
    stage.think(1_160, Thought::Ended { round });
    stage.synth_all(1_200, 1_000);
    stage.advance(20_000);
    assert_eq!(synthesized(&stage), ["照常念。"]);
    assert_eq!(saying(&stage), ["照常念。"]);
    assert_eq!(
        stage.logged(|e| matches!(e, Entry::Withheld { id: 2, .. })),
        1
    );
    assert_eq!(stage.logged(|e| matches!(e, Entry::Withheld { .. })), 1);
    // 被禁词拿掉的那一句照 LV-14 记回会话（去过括号的字）；只在括号里带词的那一句不记。
    let unsaid: Vec<Vec<String>> = stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Unsaid { texts, .. } => Some(texts),
            _ => None,
        })
        .collect();
    assert_eq!(unsaid, [vec!["样本禁词在外面。".to_string()]]);
}

/// 朗读工具交来的现成语音（LV-12）不管：它的字带括号也照样播、字幕照原样。
#[test]
fn a_voice_from_the_reading_tool_keeps_its_brackets() {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.at(
        1_200,
        Msg::Voice {
            round,
            text: "（笑）念这一段😀".to_string(),
            clip: Clip {
                audio: vec![1],
                duration: 1_000,
            },
        },
    );
    stage.think(1_300, Thought::Ended { round });
    stage.advance(10_000);
    assert_eq!(stage.plays().len(), 1);
    assert_eq!(saying(&stage), ["（笑）念这一段😀"]);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Aside { .. })), 0);
}
