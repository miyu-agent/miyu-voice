//! 施工单 LV-3 第六节：什么时候开始一轮。付费的文字不打断、排在普通文字前面、聊得正热时最多等 20 秒；聊得正热时普通、
//! 点名的文字不开始；普通的文字回最近 30 秒、最多 20 条；不确定的语音 2 秒后给一次机会、20 秒（保守 60 秒）内不给第二次；
//! 安静了很久；它选择不说时间隔翻倍、说过话以后恢复、最多 5 分钟；正有一轮时并进去。

use crate::floor::stage::{Stage, judged, paid, sentence, to_ai, written};
use crate::{Action, Event, Kind, Mode, Reason, To, What, Why};

/// 一直推到下一次「开始一轮」。
fn next_start(stage: &mut Stage) -> (u64, crate::Start) {
    let before = stage.starts().len();
    while stage.starts().len() == before {
        let due = stage.floor.deadline().expect("something to wait for");
        stage.until(due);
    }
    stage.starts().last().cloned().expect("a start")
}

fn reasons(stage: &Stage) -> Vec<(u64, Reason)> {
    stage
        .starts()
        .iter()
        .map(|(at, start)| (*at, start.reason))
        .collect()
}

/// 甲每隔 `every` 毫秒对 AI 说一句 500 毫秒的话，AI 每次回一句 1 秒的，从 `from` 到 `to`：一直聊得正热，中间有空档。
/// 只排上，不往前推。
fn chat(stage: &mut Stage, from: u64, to: u64, every: u64) {
    let mut at = from;
    while at < to {
        stage.plan(at, Event::Onset);
        stage.plan(at + 500, Event::Quiet);
        stage.plan(at + 550, to_ai(&format!("l{at}"), at + 500));
        at += every;
    }
}

#[test]
fn paid_text_does_not_interrupt_and_goes_before_plain_text() {
    let mut stage = Stage::new(1).player().backend(300, 1_000, 2);
    stage.at(0, Event::Onset);
    stage.at(500, Event::Quiet);
    stage.at(550, to_ai("l1", 500));
    stage.at(1_500, written("p1", Kind::Plain));
    stage.at(1_600, paid("m1", &["阿青"]));
    stage.until(60_000);
    assert!(
        stage.find(|action| *action == Action::Stop).is_empty(),
        "付费的文字不打断"
    );
    // 致谢没说到名字时补的那一轮（「补上名字」）不在这里看。
    let order: Vec<Reason> = reasons(&stage)
        .iter()
        .map(|(_, reason)| *reason)
        .filter(|reason| *reason != Reason::Thanks)
        .collect();
    assert_eq!(order[..3], [Reason::Addressed, Reason::Paid, Reason::Plain]);
}

#[test]
fn paid_text_waits_while_the_chat_is_hot_but_at_most_20_seconds() {
    // 一直聊得正热：付费的文字在第 20 秒以后的头一个空档开始，那时仍然聊得正热。
    let mut stage = Stage::new(2).player().backend(200, 1_000, 1);
    stage.at(0, paid("m1", &["阿青"]));
    stage.until(10);
    assert_eq!(reasons(&stage)[0].1, Reason::Paid, "不热的时候立刻开始");
    let mut stage = Stage::new(2).player().backend(200, 1_000, 1);
    chat(&mut stage, 0, 60_000, 3_000);
    stage.at(1_000, paid("m1", &["阿青"]));
    stage.until(60_000);
    let paid_start = stage
        .starts()
        .into_iter()
        .find(|(_, start)| start.reason == Reason::Paid)
        .expect("the paid text starts a round");
    assert!(
        (21_000..=24_000).contains(&paid_start.0),
        "{}",
        paid_start.0
    );
    assert!(paid_start.1.situation.hot);
    // 聊天停下来、冷下来就开始，不等满 20 秒。
    let mut stage = Stage::new(2).player().backend(200, 1_000, 1);
    chat(&mut stage, 0, 3_000, 3_000);
    stage.at(1_000, paid("m1", &["阿青"]));
    stage.until(30_000);
    let at = reasons(&stage)
        .into_iter()
        .find(|(_, reason)| *reason == Reason::Paid)
        .expect("paid")
        .0;
    assert!((11_000..21_000).contains(&at), "{at}");
}

#[test]
fn named_and_plain_text_wait_while_the_chat_is_hot() {
    let mut stage = Stage::new(3).player().backend(200, 1_000, 1);
    chat(&mut stage, 0, 40_000, 3_000);
    stage.at(1_000, written("n1", Kind::Named));
    stage.at(35_000, written("p1", Kind::Plain));
    stage.until(40_000);
    assert!(
        reasons(&stage)
            .iter()
            .all(|(_, reason)| *reason == Reason::Addressed)
    );
    stage.until(80_000);
    let later: Vec<Reason> = reasons(&stage)
        .iter()
        .filter(|(at, _)| *at >= 40_000)
        .map(|(_, reason)| *reason)
        .collect();
    assert_eq!(later, [Reason::Named, Reason::Plain]);
}

/// 一直聊到第 40 秒，其间按 `posts` 来普通的文字；交回冷下来以后开始的那一轮回的行，和按「最近 30 秒、最新的 20 条」
/// 算出来应该回的行。
fn plain_lines(posts: &[u64]) -> (Vec<String>, Vec<String>) {
    let mut stage = Stage::new(4).player().backend(200, 1_000, 1);
    chat(&mut stage, 0, 40_000, 3_000);
    for at in posts {
        stage.at(*at, written(&format!("p{at}"), Kind::Plain));
    }
    stage.until(80_000);
    let (start, plain) = stage
        .starts()
        .into_iter()
        .find(|(_, start)| start.reason == Reason::Plain)
        .expect("plain");
    let window: Vec<String> = posts
        .iter()
        .filter(|at| *at + 30_000 >= start)
        .map(|at| format!("p{at}"))
        .collect();
    let newest = window[window.len().saturating_sub(20)..].to_vec();
    (plain.lines, newest)
}

#[test]
fn plain_text_answers_the_last_30_seconds_at_most_20_posts() {
    // 四条，冷下来时（约第 50 秒）只有后两条在 30 秒以内。
    let (lines, expected) = plain_lines(&[5_000, 15_000, 25_000, 35_000]);
    assert_eq!(lines, ["p25000", "p35000"]);
    assert_eq!(lines, expected);
    // 每 0.7 秒一条：30 秒里有二十多条，只回最新的 20 条。
    let posts: Vec<u64> = (0..55).map(|index| 1_200 + index * 700).collect();
    let (lines, expected) = plain_lines(&posts);
    assert_eq!(lines.len(), 20);
    assert_eq!(lines, expected);
}

#[test]
fn unsure_speech_gets_one_chance_after_two_seconds_and_not_again_within_20_or_60() {
    let run = |mode: Mode, second: u64| {
        let mut stage = Stage::new(5).player().backend(200, 1_000, 1);
        stage.at(0, Event::Mode(mode));
        stage.at(0, Event::Onset);
        stage.at(1_000, Event::Quiet);
        stage.at(1_100, judged("u1", To::Unsure, 1_000));
        stage.at(second, Event::Onset);
        stage.at(second + 1_000, Event::Quiet);
        stage.at(second + 1_100, judged("u2", To::Unsure, second + 1_000));
        stage.until(second + 30_000);
        reasons(&stage)
    };
    // 2 秒以后给一次机会；5 秒后又一句不确定的，等到离上次 20 秒时早已不算数：不给。
    assert_eq!(run(Mode::Active, 5_000), [(3_000, Reason::Unsure)]);
    // 15 秒后的那一句：到离上次满 20 秒（第 23 秒）才给，不提前。
    assert_eq!(
        run(Mode::Active, 15_000),
        [(3_000, Reason::Unsure), (23_000, Reason::Unsure)]
    );
    // 25 秒后的那一句离上次 22 秒：给。
    assert_eq!(
        run(Mode::Active, 25_000),
        [(3_000, Reason::Unsure), (28_000, Reason::Unsure)]
    );
    // 保守时 25 秒后不给，65 秒后给。
    assert_eq!(run(Mode::Cautious, 25_000), [(3_000, Reason::Unsure)]);
    assert_eq!(
        run(Mode::Cautious, 65_000),
        [(3_000, Reason::Unsure), (68_000, Reason::Unsure)]
    );
    // 2 秒之内又有人开口：不算空档，等这句话结束 2 秒以后（判断是别的，就不给）。
    let mut stage = Stage::new(5);
    stage.at(0, Event::Onset);
    stage.at(1_000, Event::Quiet);
    stage.at(1_100, judged("u1", To::Unsure, 1_000));
    stage.at(2_500, Event::Onset);
    stage.at(3_500, Event::Quiet);
    stage.at(3_600, judged("o1", To::Other, 3_500));
    stage.until(20_000);
    assert!(stage.starts().is_empty());
}

#[test]
fn a_long_silence_starts_a_round_after_40_or_90_seconds() {
    let mut stage = Stage::new(6);
    stage.at(0, Event::Onset);
    stage.at(1_000, Event::Quiet);
    stage.until(40_999);
    assert!(stage.starts().is_empty());
    stage.until(41_000);
    assert_eq!(reasons(&stage), [(41_000, Reason::Silence)]);
    let mut stage = Stage::new(6);
    stage.at(0, Event::Mode(Mode::Cautious));
    stage.at(0, Event::Onset);
    stage.at(1_000, Event::Quiet);
    stage.at(30_000, written("p1", Kind::Plain));
    stage.at(30_000, Event::RoundEnded { round: 1 });
    stage.until(200_000);
    let silence: Vec<u64> = reasons(&stage)
        .iter()
        .filter(|(_, reason)| *reason == Reason::Silence)
        .map(|(at, _)| *at)
        .collect();
    assert_eq!(silence.first(), Some(&120_000), "最后一条文字以后 90 秒");
}

#[test]
fn choosing_not_to_speak_doubles_the_interval_up_to_five_minutes_and_speaking_resets_it() {
    // 安静了很久开始的一轮都一句话不出：40 → 80 → 160 → 300（封顶）→ 300 秒。
    let mut stage = Stage::new(7);
    stage.at(0, Event::Onset);
    stage.at(1_000, Event::Quiet);
    let mut ends = Vec::new();
    for round in 1..=5 {
        let (at, start) = next_start(&mut stage);
        assert_eq!(start.round, round);
        stage.at(at + 100, Event::RoundEnded { round });
        ends.push(at + 100);
        assert!(stage.plays().is_empty(), "它选择不说：没有任何播放");
    }
    let starts: Vec<u64> = stage.starts().iter().map(|(at, _)| *at).collect();
    let gaps: Vec<u64> = starts[1..]
        .iter()
        .zip(&ends)
        .map(|(start, end)| start - end)
        .collect();
    assert_eq!(starts[0], 41_000);
    assert_eq!(gaps, [80_000, 160_000, 300_000, 300_000]);
    assert!(stage.notes().iter().any(|(_, note)| note.what
        == What::Double(Reason::Silence, 80_000)
        && note.why == Why::Silent));
    // 真的说了话以后恢复 40 秒。
    let (at, start) = next_start(&mut stage);
    stage.at(at + 100, Event::RoundStarted { round: start.round });
    stage.at(at + 200, sentence(start.round, 1, 1_000));
    stage.at(at + 300, Event::RoundEnded { round: start.round });
    stage.at(at + 1_200, Event::PlayEnded { id: 1 });
    stage.until(at + 1_200 + 40_000);
    assert_eq!(
        stage.starts().last().map(|(next, _)| *next),
        Some(at + 1_200 + 40_000)
    );
}

#[test]
fn speaking_to_the_ai_during_a_round_merges_into_it() {
    let mut stage = Stage::new(8).player();
    stage.at(0, to_ai("l1", 0));
    stage.at(100, sentence(1, 1, 5_000));
    stage.at(1_000, Event::Onset);
    stage.at(1_300, Event::Quiet);
    stage.at(1_400, to_ai("l2", 1_300));
    assert_eq!(
        stage.find(|action| matches!(action, Action::Merge { .. })),
        [(
            1_400,
            Action::Merge {
                round: 1,
                line: "l2".to_string()
            }
        )]
    );
    assert_eq!(stage.starts().len(), 1, "同一时刻只有一轮");
    // 后端已经说完、只剩没播完的句子时，等它播完再开始，不并进去。
    stage.at(1_500, Event::RoundEnded { round: 1 });
    stage.at(2_000, to_ai("l3", 2_000));
    assert!(stage.noted(What::Defer));
    assert_eq!(stage.starts().len(), 1);
    stage.until(10_000);
    let starts = stage.starts();
    assert_eq!(starts.len(), 2);
    assert_eq!(
        (starts[1].1.reason, starts[1].1.lines.clone()),
        (Reason::Addressed, vec!["l3".to_string()])
    );
}
