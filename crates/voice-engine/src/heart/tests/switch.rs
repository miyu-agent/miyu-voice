//! 施工 LV-11 第二节乙：`Control::Switch`。场控收到换会话；「对谁说」忘掉最近的文字、接话的窗口、「对它说」的开关，说过的
//! 话照旧；行号的本子里旧的行留着，但不再因为它们开始一轮；切换时有人在说话不就地结束这一句。

use voice_floor::{Basis, Kind, Reason, To, Why, Written};

use super::stage::{Call, Stage, named_config};
use crate::{Control, Entry, Msg, Thought};

fn switch(stage: &mut Stage, at: u64) {
    stage.at(
        at,
        Msg::Control(Control::Switch {
            plain_after: None,
            speak_max: None,
        }),
    );
}

/// 最后一句话的判断：对谁说、依据。
fn last_verdict(stage: &Stage) -> (To, Basis) {
    stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find_map(|entry| match entry {
            Entry::Judged { verdict, .. } => Some((verdict.to.clone(), verdict.basis.clone())),
            _ => None,
        })
        .unwrap()
}

fn starts(stage: &Stage) -> Vec<Reason> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Start { reason, .. } => Some(reason),
            _ => None,
        })
        .collect()
}

/// 「对它说」开着、AI 刚对这个人说完（接话的窗口）、最近的文字：切换以后都不算了；说过的话还在。
#[test]
fn a_switch_forgets_the_switch_the_reply_window_and_the_texts_but_not_the_voices() {
    let run = |switched: bool| {
        let mut stage = Stage::new(named_config());
        stage.say(0, "小满，说点什么");
        let round = stage.round();
        stage.think(1_200, Thought::Started { round });
        stage.think(
            1_300,
            Thought::Text {
                round,
                text: "好的。".to_string(),
            },
        );
        stage.think(1_400, Thought::Ended { round });
        stage.synth_all(1_500, 1_000);
        stage.advance(3_000);
        stage.post(
            3_100,
            Msg::Written(Written {
                id: "T1".to_string(),
                from: "样本观众".to_string(),
                text: "今天天气怎么样".to_string(),
                kind: Kind::Plain,
            }),
        );
        let turns = stage.heart.held().whom.1;
        if switched {
            switch(&mut stage, 3_200);
        }
        let held = stage.heart.held().whom;
        stage.say(3_500, "那就这样吧");
        let reply = last_verdict(&stage);
        stage.at(6_000, Msg::Control(Control::Address(true)));
        if switched {
            switch(&mut stage, 6_100);
        }
        stage.say(6_500, "随便说说");
        (held, turns, reply.0, last_verdict(&stage).0)
    };
    let (held, turns, reply, address) = run(false);
    assert_eq!(held, (1, turns));
    assert_eq!((reply, address), (To::Ai, To::Ai));
    let (held, turns, reply, address) = run(true);
    assert_eq!(held, (0, turns));
    assert_eq!((reply, address), (To::Unsure, To::Unsure));
}

/// 场控收到换会话（记一笔，原因 `Switch`，不是「让它停」）；切换时有人正在说话，不交「就地结束这一句」（不同于关掉「对它说」）。
#[test]
fn a_switch_reaches_the_floor_and_does_not_cut_a_voice_short() {
    let mut stage = Stage::new(named_config());
    stage.at(0, Msg::Onset { at: 0 });
    switch(&mut stage, 500);
    let mut other = Stage::new(named_config());
    other.at(0, Msg::Control(Control::Address(true)));
    other.at(100, Msg::Onset { at: 100 });
    other.at(500, Msg::Control(Control::Address(false)));
    assert!(!stage.calls().contains(&Call::EndUtterance));
    assert!(other.calls().contains(&Call::EndUtterance));
    let switched =
        stage.logged(|entry| matches!(entry, Entry::Floor(note) if note.why == Why::Switch));
    assert_eq!(switched, 1);
    let hushed = stage.logged(|entry| matches!(entry, Entry::Floor(note) if note.why == Why::Hush));
    assert_eq!(hushed, 0);
}

/// 旧的行：本子里还认得说话人（宿主要靠它），但切换以前等着的「不确定」那一句不再开始一轮。
#[test]
fn old_lines_stay_in_the_book_but_start_nothing() {
    let run = |switched: bool| {
        let mut stage = Stage::new(named_config());
        stage.say(0, "这个怎么弄");
        if switched {
            switch(&mut stage, 1_500);
        }
        stage.advance(10_000);
        (stage.heart.speaker_of("L1"), starts(&stage))
    };
    assert_eq!(run(false), (Some("阿青".to_string()), vec![Reason::Unsure]));
    assert_eq!(run(true), (Some("阿青".to_string()), vec![]));
}

/// 施工 LV-17：切换带的 `plain_after` 和换会话一起交给场控。AI 说完以后 5 秒来的普通文字，带 12 秒的到 12 秒才开一轮；
/// 不带的照配置里的 4 秒，来了就开；再切到不带的会话回到 4 秒。
#[test]
fn a_switch_hands_its_plain_after_to_the_floor() {
    let run = |first: Option<u64>, second: Option<u64>| {
        let mut stage = Stage::new(named_config());
        stage.at(
            0,
            Msg::Control(Control::Switch {
                plain_after: first,
                speak_max: None,
            }),
        );
        stage.post(
            100,
            Msg::Written(Written {
                id: "T1".to_string(),
                from: "样本观众".to_string(),
                text: "小满在吗".to_string(),
                kind: Kind::Named,
            }),
        );
        let round = stage.round();
        stage.think(200, Thought::Started { round });
        stage.think(
            300,
            Thought::Text {
                round,
                text: "在的。".to_string(),
            },
        );
        stage.think(400, Thought::Ended { round });
        stage.synth_all(500, 1_000);
        stage.advance(4_000);
        let (played, _) = *stage.plays().last().unwrap();
        let end = played + 1_000;
        if second != first {
            let switch = Control::Switch {
                plain_after: second,
                speak_max: None,
            };
            stage.at(end + 1_000, Msg::Control(switch));
        }
        stage.post(
            end + 5_000,
            Msg::Written(Written {
                id: "T2".to_string(),
                from: "样本观众".to_string(),
                text: "今天玩什么".to_string(),
                kind: Kind::Plain,
            }),
        );
        stage.advance(end + 20_000);
        let plain = stage
            .timed()
            .into_iter()
            .find_map(|(at, call)| match call {
                Call::Start {
                    reason: Reason::Plain,
                    ..
                } => Some(at),
                _ => None,
            })
            .unwrap();
        plain - end
    };
    assert_eq!(run(Some(12_000), Some(12_000)), 12_000);
    assert_eq!(run(None, None), 5_000);
    assert_eq!(run(Some(12_000), None), 5_000);
}
