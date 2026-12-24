//! 施工 LV-73：「它选择不说」翻的倍，只由和它有关的一轮说了话恢复：不确定的由不确定、人对 AI 说话的恢复，安静了很久的由它自
//! 己恢复；中间回了几条文字，两种都接着翻。

use crate::floor::stage::{Stage, judged, sentence, to_ai, written};
use crate::{Event, FloorConfig, Kind, Reason, To};

/// 走到下一次开轮：交回编号、原因、时刻。
fn next(stage: &mut Stage) -> (u64, Reason, u64) {
    let before = stage.starts().len();
    for _ in 0..1_000 {
        if let Some((at, start)) = stage.starts().get(before) {
            return (start.round, start.reason, *at);
        }
        let due = stage.floor.deadline().expect("something to wait for");
        stage.until(due);
    }
    panic!("no round started");
}

/// 最近开的那一轮说一句 1 秒的话就结束：交回说完的时刻。
fn speak(stage: &mut Stage) -> u64 {
    let (at, start) = stage.starts().pop().expect("a round");
    let round = start.round;
    stage.at(at + 100, sentence(round, round, 1_000));
    stage.at(at + 110, Event::RoundEnded { round });
    for _ in 0..1_000 {
        if let Some((played, _)) = stage.plays().iter().find(|(_, id)| *id == round) {
            let end = played + 1_000;
            stage.until(end);
            return end;
        }
        let due = stage.floor.deadline().expect("the sentence waits");
        stage.until(due);
    }
    panic!("the sentence never played");
}

/// 普通弹幕的回答说一句。
fn answer_a_text(stage: &mut Stage, at: u64) -> u64 {
    stage.post(at, written(&format!("p{at}"), Kind::Plain));
    assert_eq!(stage.starts().pop().unwrap().1.reason, Reason::Plain);
    speak(stage)
}

/// 人对 AI 说话的回答说一句。
fn answer_a_person(stage: &mut Stage, at: u64) -> u64 {
    stage.at(at, to_ai(&format!("a{at}"), at));
    assert_eq!(stage.starts().pop().unwrap().1.reason, Reason::Addressed);
    speak(stage)
}

/// 三次不确定的都不说，头两次以后各由 `between` 说一句：四次各在什么时候开的。不确定的话一直算数、不会自己开口，只看间隔。
fn four_unsure_rounds(between: fn(&mut Stage, u64) -> u64) -> Vec<u64> {
    let config = FloorConfig {
        unsure_keep: 10_000_000,
        silence: 10_000_000,
        give_way: 0,
        plain_after: 0,
        ..FloorConfig::default()
    };
    let mut stage = Stage::with(config, 21).player();
    let mut spoken = 0;
    let mut starts = Vec::new();
    for turn in 0..4 {
        let at = spoken + 1_000;
        stage.at(at, Event::Onset { at });
        stage.at(at + 500, Event::Quiet { at: at + 500 });
        stage.at(at + 600, judged(&format!("u{turn}"), To::Unsure, at + 500));
        let (round, reason, at) = next(&mut stage);
        assert_eq!(reason, Reason::Unsure);
        starts.push(at);
        stage.at(at + 100, Event::RoundEnded { round });
        spoken = if turn < 2 {
            between(&mut stage, at + 2_000)
        } else {
            at + 2_000
        };
    }
    starts
}

#[test]
fn answering_texts_does_not_bring_back_the_unsure_rounds() {
    // 20 秒一次，不说一次翻一倍：40、80、160 秒。
    let starts = four_unsure_rounds(answer_a_text);
    let gaps: Vec<u64> = starts.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert_eq!(gaps, [40_000, 80_000, 160_000]);
}

#[test]
fn answering_a_person_brings_the_unsure_rounds_back() {
    // 中间说了两次话，每次恢复 20 秒；第三次不说以后没有说过话，翻一倍。
    let starts = four_unsure_rounds(answer_a_person);
    let gaps: Vec<u64> = starts.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert_eq!(gaps, [20_000, 20_000, 40_000]);
}

/// 安静了很久的三次都不说，头两次以后各由 `between` 说一句：第二、三、四次各在安静了多久以后开的。
fn silence_after(between: fn(&mut Stage, u64) -> u64) -> Vec<u64> {
    let mut stage = Stage::new(22).player();
    stage.at(0, Event::Tick);
    let mut quiet_since = 0;
    let mut gaps = Vec::new();
    for turn in 0..4 {
        let (round, reason, at) = next(&mut stage);
        assert_eq!(reason, Reason::Silence);
        gaps.push(at - quiet_since);
        stage.at(at + 100, Event::RoundEnded { round });
        quiet_since = if turn < 2 {
            between(&mut stage, at + 2_000)
        } else {
            at + 100
        };
    }
    assert_eq!(gaps.remove(0), 40_000);
    gaps
}

#[test]
fn neither_texts_nor_people_bring_back_the_silence_rounds() {
    // 40 秒一次，不说一次翻一倍：80、160 秒，到 300 秒封顶。
    assert_eq!(silence_after(answer_a_text), [80_000, 160_000, 300_000]);
    assert_eq!(silence_after(answer_a_person), [80_000, 160_000, 300_000]);
}

#[test]
fn a_silence_round_that_speaks_brings_the_silence_rounds_back() {
    let mut stage = Stage::new(23).player();
    stage.at(0, Event::Tick);
    let (round, _, at) = next(&mut stage);
    stage.at(at + 100, Event::RoundEnded { round });
    let (_, reason, second) = next(&mut stage);
    assert_eq!((reason, second), (Reason::Silence, at + 100 + 80_000));
    let end = speak(&mut stage);
    let (_, reason, third) = next(&mut stage);
    assert_eq!((reason, third), (Reason::Silence, end + 40_000));
}

/// 换会话照旧两种都恢复。
#[test]
fn a_switch_brings_both_back() {
    let mut stage = Stage::new(24).player();
    stage.at(0, Event::Tick);
    let (round, _, at) = next(&mut stage);
    stage.at(at + 100, Event::RoundEnded { round });
    let switched = at + 1_000;
    stage.at(
        switched,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    let (_, reason, at) = next(&mut stage);
    assert_eq!((reason, at), (Reason::Silence, switched + 40_000));
}
