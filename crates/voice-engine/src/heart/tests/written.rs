//! 施工 LV-9：文字参与者交进来的一条（记进行号的本子、交给「对谁说」和场控），以及字幕用的几条记录（判断带字、一轮的
//! 开始和结束、一句开始播和播完）。

use voice_floor::{Basis, Kind, Reason, To, Written};

use super::stage::{Call, Stage, named_config};
use crate::{Control, Entry, Msg, RoundState, Thought};

fn written(id: &str, from: &str, text: &str, kind: Kind) -> Msg {
    Msg::Written(Written {
        id: id.to_string(),
        from: from.to_string(),
        text: text.to_string(),
        kind,
    })
}

/// 开始过的轮：原因和回的行。
fn starts(stage: &Stage) -> Vec<(Reason, Vec<String>)> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Start { reason, lines, .. } => Some((reason, lines)),
            _ => None,
        })
        .collect()
}

/// 记录里的几种字幕用的条目，照先后。
fn captions(stage: &Stage) -> Vec<Entry> {
    stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter(|entry| {
            matches!(
                entry,
                Entry::Judged { .. }
                    | Entry::Round { .. }
                    | Entry::Saying { .. }
                    | Entry::Said { .. }
            )
        })
        .cloned()
        .collect()
}

/// 普通的一条：行号的本子里说话人是发的人；没人说话、离 AI 上次说话够久时开始一轮，回的就是这一行。
#[test]
fn a_written_line_is_booked_under_its_sender_and_starts_a_plain_round() {
    let mut stage = Stage::new(named_config());
    stage.post(1_000, written("T5", "样本观众", "今天玩什么", Kind::Plain));
    assert_eq!(stage.heart.speaker_of("T5").as_deref(), Some("样本观众"));
    assert_eq!(stage.heart.held().whom.0, 1);
    stage.advance(20_000);
    assert_eq!(starts(&stage), [(Reason::Plain, vec!["T5".to_string()])]);
}

/// 付费的一条原样交给场控：致谢没说到名字，场控补一轮，回的还是这一行。
#[test]
fn a_paid_line_keeps_its_words_and_a_reply_without_them_is_followed_up() {
    let mut stage = Stage::new(named_config());
    let words = vec!["样本观众".to_string()];
    stage.post(
        1_000,
        written("T7", "样本观众", "加油", Kind::Paid { words }),
    );
    stage.advance(1_500);
    let round = stage.round();
    stage.think(1_600, Thought::Started { round });
    stage.think(
        1_700,
        Thought::Text {
            round,
            text: "谢谢你的支持！".to_string(),
        },
    );
    stage.think(1_800, Thought::Ended { round });
    stage.synth_all(1_900, 1_000);
    stage.advance(30_000);
    assert_eq!(
        starts(&stage),
        [
            (Reason::Paid, vec!["T7".to_string()]),
            (Reason::Thanks, vec!["T7".to_string()]),
        ]
    );
}

/// 「念弹幕」：主播把最近的一条文字念出来，判断是对文字参与者说的，回的是那一行。
#[test]
fn reading_a_written_line_aloud_is_said_to_the_post() {
    let mut stage = Stage::new(named_config());
    stage.post(
        1_000,
        written("T3", "样本观众", "这游戏叫什么", Kind::Plain),
    );
    stage.say(7_000, "这游戏教什么名字啊");
    let verdicts: Vec<(To, bool)> = stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|entry| match entry {
            Entry::Judged { verdict, .. } => Some((
                verdict.to.clone(),
                matches!(verdict.basis, Basis::Resemble { .. }),
            )),
            _ => None,
        })
        .collect();
    let to = To::Post {
        id: "T3".to_string(),
        from: "样本观众".to_string(),
    };
    assert_eq!(verdicts, [(to, true)]);
}

/// 字幕用的记录：判断带着认出来的字；一轮开始、每一句开始播和播完、一轮结束，照先后。
#[test]
fn a_spoken_round_leaves_captions_in_order() {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.think(1_200, Thought::Started { round });
    stage.think(
        1_300,
        Thought::Text {
            round,
            text: "第一句。第二句。".to_string(),
        },
    );
    stage.think(1_400, Thought::Ended { round });
    stage.synth_all(1_500, 1_000);
    stage.advance(10_000);
    let got = captions(&stage);
    assert!(
        matches!(&got[0], Entry::Judged { text, speaker, .. } if text == "小满，说点什么" && speaker == "阿青"),
        "{got:?}"
    );
    let rest: Vec<String> = got[1..].iter().map(short).collect();
    assert_eq!(
        rest,
        [
            format!("round {round} Started"),
            format!("saying {round} 1 第一句。 1000"),
            format!("said {round} 1 true"),
            format!("saying {round} 2 第二句。 1000"),
            format!("said {round} 2 true"),
            format!("round {round} Ended"),
        ]
    );
}

/// 一句都没出就结束的一轮记成「它选择不说」；被「让它停」停下的那一句记成没播完，这一轮记成被打断。
#[test]
fn silent_and_interrupted_rounds_are_told_apart() {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，在吗");
    let first = stage.round();
    stage.think(1_200, Thought::Started { round: first });
    stage.think(1_300, Thought::Ended { round: first });
    stage.advance(5_000);
    stage.say(10_000, "小满，讲个故事");
    let second = stage.round();
    stage.think(11_200, Thought::Started { round: second });
    stage.think(
        11_300,
        Thought::Text {
            round: second,
            text: "很久以前。后来".to_string(),
        },
    );
    stage.synth_all(11_400, 5_000);
    stage.at(12_000, Msg::Control(Control::Hush));
    stage.advance(20_000);
    let got: Vec<String> = captions(&stage)
        .iter()
        .filter(|entry| !matches!(entry, Entry::Judged { .. }))
        .map(short)
        .collect();
    assert_eq!(
        got,
        [
            format!("round {first} Started"),
            format!("round {first} Silent"),
            format!("round {second} Started"),
            format!("saying {second} 1 很久以前。 5000"),
            format!("said {second} 1 false"),
            format!("round {second} Interrupted"),
        ]
    );
}

fn short(entry: &Entry) -> String {
    match entry {
        Entry::Round { round, state } => format!("round {round} {state:?}"),
        Entry::Saying {
            round,
            id,
            text,
            duration,
        } => format!("saying {round} {id} {text} {duration}"),
        Entry::Said {
            round,
            id,
            finished,
        } => format!("said {round} {id} {finished}"),
        other => format!("{other:?}"),
    }
}

/// 没记过「开始播了」的一句被停下，不记「播完了」（嘴还没开始播，场控就叫停了）。
#[test]
fn a_sentence_stopped_before_it_started_leaves_no_said() {
    let mut stage = Stage::new(named_config()).manual_mouth();
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.think(1_200, Thought::Started { round });
    stage.think(
        1_300,
        Thought::Text {
            round,
            text: "第一句。然后".to_string(),
        },
    );
    stage.synth_all(1_400, 3_000);
    stage.advance(2_000);
    assert!(stage.calls().contains(&Call::Play(1)));
    stage.at(2_100, Msg::Control(Control::Hush));
    let said = stage.logged(|entry| matches!(entry, Entry::Said { .. } | Entry::Saying { .. }));
    assert_eq!(said, 0);
    assert_eq!(
        stage.logged(|entry| matches!(
            entry,
            Entry::Round {
                state: RoundState::Interrupted,
                ..
            }
        )),
        1
    );
}
