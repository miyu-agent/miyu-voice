//! 施工 LV-14 第三节乙：带了禁词的句子不合成、不播、不记「开始播了」，作为「没有声音、时长 0」的一句交给场控，场控说播时报
//! 「停了、播了 0 毫秒」；这一轮不是「它选择不说」；字在这一轮结束或者被打断时和别的没说出来的合成一条告诉头脑。另钉住三样
//! 已知的副作用（协调方 12-16 认可）：它前面照样等间隔；它「停下」的时刻被场控记成 AI 上一次出声的时刻；场控照「播过」把
//! 加倍清掉。

use voice_floor::{Kind, Reason, Row, What, Why, Written};

use super::stage::{Call, Stage, named_config};
use crate::{Clip, Control, Entry, Heard, Msg, RoundState, Speakable, Thought};

const WORD: &str = "样本禁词";

fn stage_with(speakable: Option<Speakable>) -> Stage {
    let mut stage = match speakable {
        Some(speakable) => Stage::with(named_config(), speakable),
        None => Stage::new(named_config()),
    };
    stage.at(0, Msg::Banned(vec![WORD.to_string(), "  ".to_string()]));
    stage
}

fn text(stage: &mut Stage, at: u64, round: u64, text: &str) {
    stage.think(
        at,
        Thought::Text {
            round,
            text: text.to_string(),
        },
    );
}

fn written(stage: &mut Stage, at: u64, id: &str, kind: Kind) {
    let written = Written {
        id: id.to_string(),
        from: "样本观众".to_string(),
        text: "随便".to_string(),
        kind,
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

fn unsaid_calls(stage: &Stage) -> Vec<Vec<String>> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Unsaid { texts, .. } => Some(texts),
            _ => None,
        })
        .collect()
}

fn starts(stage: &Stage) -> Vec<(u64, Reason)> {
    stage
        .timed()
        .into_iter()
        .filter_map(|(at, call)| match call {
            Call::Start { reason, .. } => Some((at, reason)),
            _ => None,
        })
        .collect()
}

/// 乙 1：中间那一句带了词：不合成、不播、不记开始播；记一笔不带字；另两句照常；这一轮记「结束」；字在结束时告诉头脑。
/// 日志里搜不到词和那一句的字（验收第 5 条）。
#[test]
fn the_middle_sentence_is_withheld_and_only_noted_without_its_text() {
    let mut stage = stage_with(None);
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.think(1_200, Thought::Started { round });
    text(
        &mut stage,
        1_300,
        round,
        "第一句。第二句带样本禁词。第三句。",
    );
    stage.think(1_400, Thought::Ended { round });
    stage.synth_all(1_500, 1_000);
    stage.advance(20_000);
    assert_eq!(synthesized(&stage), ["第一句。", "第三句。"]);
    let plays: Vec<u64> = stage.plays().into_iter().map(|(_, id)| id).collect();
    assert_eq!(plays, [1, 3]);
    assert_eq!(
        stage.logged(|e| *e
            == Entry::Withheld {
                round,
                id: 2,
                word: 0
            }),
        1
    );
    assert_eq!(
        stage.logged(|e| matches!(e, Entry::Saying { id: 2, .. } | Entry::Said { id: 2, .. })),
        0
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
    assert_eq!(
        unsaid_calls(&stage),
        [vec!["第二句带样本禁词。".to_string()]]
    );
    let logged = format!("{:?}", stage.entries.lock().unwrap());
    assert!(
        !logged.contains(WORD) && !logged.contains("第二句"),
        "{logged}"
    );
}

/// 甲：比的是原文和「念得出来」转换以后的字，任何一个带了就算；词表换成空的就不过滤了。
#[test]
fn the_cleaned_text_counts_too_and_an_empty_list_filters_nothing() {
    let speakable: Speakable = Box::new(|text: &str| Some(text.replace('*', "")));
    let mut stage = stage_with(Some(speakable));
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    text(
        &mut stage,
        1_300,
        round,
        "样*本*禁词在这里。干净的一句。还有",
    );
    assert_eq!(synthesized(&stage), ["干净的一句。"]);
    stage.at(1_400, Msg::Banned(Vec::new()));
    assert_eq!(stage.logged(|e| *e == Entry::Banned { words: 0 }), 1);
    text(&mut stage, 1_500, round, "样本禁词又来了。结束");
    assert_eq!(
        synthesized(&stage),
        ["干净的一句。", "还有样本禁词又来了。"]
    );
}

/// 乙 2：一轮的句子全被拿掉：没有声音、不压低，可是这一轮记「结束」不是「不说」，场控不把间隔加倍。
#[test]
fn a_round_of_only_withheld_sentences_is_not_silent() {
    let mut stage = stage_with(None);
    written(&mut stage, 1_000, "T1", Kind::Plain);
    let round = stage.round();
    stage.think(1_100, Thought::Started { round });
    text(&mut stage, 1_200, round, "样本禁词一。样本禁词二。");
    stage.think(1_300, Thought::Ended { round });
    stage.advance(5_000);
    assert!(stage.plays().is_empty());
    assert!(
        !stage
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Volume(_)))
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
    assert_eq!(
        stage.logged(|e| matches!(
            e,
            Entry::Round {
                state: RoundState::Silent,
                ..
            }
        )),
        0
    );
    assert_eq!(
        stage.logged(|e| matches!(e, Entry::Floor(note) if matches!(note.what, What::Double(..)))),
        0
    );
    assert_eq!(
        unsaid_calls(&stage),
        [vec!["样本禁词一。".to_string(), "样本禁词二。".to_string()]]
    );
}

/// 副作用一：被拿掉的那一句前面照样等间隔（回应刚说完话的人，200 到 600 毫秒）。
#[test]
fn side_effect_the_withheld_sentence_still_waits_its_gap() {
    let mut stage = stage_with(None);
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    text(&mut stage, 1_150, round, "样本禁词。");
    stage.think(1_160, Thought::Ended { round });
    stage.advance(3_000);
    let waited: Vec<u64> = stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|e| match e {
            Entry::Floor(note)
                if note.what == What::Play(1) && note.why == Why::Row(Row::Reply) =>
            {
                Some(note.waited)
            }
            _ => None,
        })
        .collect();
    assert_eq!(waited.len(), 1);
    assert!((200..=600).contains(&waited[0]), "{waited:?}");
    assert!(stage.plays().is_empty());
}

/// 副作用二：它「停下」的时刻被场控记成 AI 上一次出声的时刻：后面的普通文字要离那一刻 4 秒才开始。
#[test]
fn side_effect_its_stop_counts_as_the_ai_last_sound() {
    let mut stage = stage_with(None);
    written(&mut stage, 1_000, "N1", Kind::Named);
    let round = stage.round();
    text(&mut stage, 1_200, round, "样本禁词。");
    stage.think(1_300, Thought::Ended { round });
    written(&mut stage, 2_000, "T2", Kind::Plain);
    stage.advance(10_000);
    assert_eq!(
        starts(&stage),
        [(1_000, Reason::Named), (5_300, Reason::Plain)]
    );
}

/// 副作用三：原来场控照「播过」把加倍清掉（一轮不说翻了倍以后，一轮全被拿掉的，下一条普通文字照原值 4 秒）。施工 LV-36 起
/// 普通文字不翻倍：一轮不说以后下一条来了就开；一轮全被拿掉的，下一条照旧离它停下的那一刻 4 秒。
#[test]
fn side_effect_no_doubling_and_the_stop_still_counts() {
    let mut stage = stage_with(None);
    written(&mut stage, 1_000, "T1", Kind::Plain);
    stage.think(1_100, Thought::Ended { round: 1 });
    assert_eq!(
        stage.logged(
            |e| matches!(e, Entry::Floor(note) if note.what == What::Double(Reason::Plain, 8_000))
        ),
        0
    );
    written(&mut stage, 2_000, "T2", Kind::Plain);
    stage.advance(9_100);
    text(&mut stage, 9_200, 2, "样本禁词。");
    stage.think(9_300, Thought::Ended { round: 2 });
    written(&mut stage, 9_400, "T3", Kind::Plain);
    stage.advance(20_000);
    let at: Vec<u64> = starts(&stage).into_iter().map(|(at, _)| at).collect();
    assert_eq!(at, [1_000, 2_000, 13_300]);
}

/// 打断时：被拿掉、还排在场控里的那一句和后面没说出来的合成一条，照原来的先后；它不算「说到了哪一句」。
#[test]
fn an_interruption_merges_withheld_and_unsaid_in_order() {
    let mut stage = stage_with(None);
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    text(
        &mut stage,
        1_150,
        round,
        "第一句很长。第二句样本禁词。第三句。还",
    );
    stage.synth_all(1_160, 5_000);
    stage.advance(2_000);
    let first = stage.plays()[0].0;
    *stage.position.lock().unwrap() = Some(2_000);
    stage.at(first + 1_000, Msg::Control(Control::Hush));
    let heard = stage.calls().into_iter().find_map(|call| match call {
        Call::Interrupt { heard, .. } => Some(heard),
        _ => None,
    });
    assert_eq!(
        heard,
        Some(Heard {
            done: Vec::new(),
            cut: Some("第一".to_string())
        })
    );
    assert_eq!(
        unsaid_calls(&stage),
        [vec!["第二句样本禁词。".to_string(), "第三句。".to_string()]]
    );
}

/// 打断时：已经被场控「停下」了的那一句（在前面）和后面排着的合成一条；它不在「说完了的」里。
#[test]
fn a_withheld_sentence_already_stopped_is_merged_too() {
    let mut stage = stage_with(None);
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    text(&mut stage, 1_150, round, "样本禁词在前。第二句。第三句。还");
    stage.synth_all(1_160, 5_000);
    stage.advance(2_000);
    let first = stage.plays()[0];
    assert_eq!(first.1, 2);
    stage.at(first.0 + 1_000, Msg::Control(Control::Hush));
    let done = stage.calls().into_iter().find_map(|call| match call {
        Call::Interrupt { heard, .. } => Some(heard.done),
        _ => None,
    });
    assert_eq!(done, Some(Vec::new()));
    assert_eq!(
        unsaid_calls(&stage),
        [vec!["样本禁词在前。".to_string(), "第三句。".to_string()]]
    );
}

/// 乙 4：付费的名字只在被拿掉的那一句里：场控认为没说到，照现有规则补一轮。
#[test]
fn a_name_only_in_a_withheld_sentence_gets_a_follow_up() {
    let mut stage = stage_with(None);
    written(
        &mut stage,
        1_000,
        "P1",
        Kind::Paid {
            words: vec!["阿青".to_string()],
        },
    );
    let round = stage.round();
    text(&mut stage, 1_100, round, "谢谢阿青的样本禁词。祝你开心。");
    stage.think(1_200, Thought::Ended { round });
    stage.synth_all(1_300, 1_000);
    stage.advance(20_000);
    let reasons: Vec<Reason> = starts(&stage)
        .into_iter()
        .map(|(_, reason)| reason)
        .collect();
    assert_eq!(reasons, [Reason::Paid, Reason::Thanks]);
}

/// 乙 3：朗读工具交来的一句，文字带了词就不播；干净的照常。
#[test]
fn a_voice_with_a_banned_word_is_withheld() {
    let mut stage = stage_with(None);
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    let clip = || Clip {
        audio: vec![1],
        duration: 1_000,
    };
    stage.at(
        1_200,
        Msg::Voice {
            round,
            text: "念样本禁词".to_string(),
            clip: clip(),
        },
    );
    stage.at(
        1_300,
        Msg::Voice {
            round,
            text: "念干净的".to_string(),
            clip: clip(),
        },
    );
    stage.think(1_400, Thought::Ended { round });
    stage.advance(10_000);
    let plays: Vec<u64> = stage.plays().into_iter().map(|(_, id)| id).collect();
    assert_eq!(plays, [2]);
    assert_eq!(
        stage.logged(|e| *e
            == Entry::Withheld {
                round,
                id: 1,
                word: 0
            }),
        1
    );
    assert_eq!(unsaid_calls(&stage), [vec!["念样本禁词".to_string()]]);
}
