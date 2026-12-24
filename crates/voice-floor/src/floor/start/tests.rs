//! 施工单 LV-3 第六节：什么时候开始一轮。付费的文字不打断、排在普通文字前面、聊得正热时最多等 20 秒；聊得正热时普通、
//! 点名的文字不开始；一条文字一轮、照交来的先后、不过期（施工 LV-36，原来是普通的文字回最近 30 秒、最多 20 条）；不确定的
//! 语音 2 秒后给一次机会、20 秒（保守 60 秒）内不给第二次；安静了很久；它选择不说时间隔翻倍、说过话以后恢复、最多 5 分钟；
//! 正有一轮时并进去。施工 LV-36 的单位（报好、撤掉、后续、队头没好就等）另在 `units/tests.rs`。

use crate::floor::stage::{Stage, judged, paid, ready, sentence, to_ai, withdraw, written};
use crate::{Action, Event, Floor, FloorConfig, Kind, Mode, Reason, To, Took, What, Why};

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
        stage.plan(at, Event::Onset { at });
        stage.plan(at + 500, Event::Quiet { at: at + 500 });
        stage.plan(at + 550, to_ai(&format!("l{at}"), at + 500));
        at += every;
    }
}

#[test]
fn paid_text_does_not_interrupt_and_goes_before_plain_text() {
    let mut stage = Stage::new(1).player().backend(300, 1_000, 2);
    stage.at(0, Event::Onset { at: 0 });
    stage.at(500, Event::Quiet { at: 500 });
    stage.at(550, to_ai("l1", 500));
    stage.post(1_500, written("p1", Kind::Plain));
    stage.post(1_600, paid("m1", &["阿青"]));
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
    stage.post(0, paid("m1", &["阿青"]));
    stage.until(10);
    assert_eq!(reasons(&stage)[0].1, Reason::Paid, "不热的时候立刻开始");
    let mut stage = Stage::new(2).player().backend(200, 1_000, 1);
    chat(&mut stage, 0, 60_000, 3_000);
    stage.post(1_000, paid("m1", &["阿青"]));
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
    stage.post(1_000, paid("m1", &["阿青"]));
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
    stage.post(1_000, written("n1", Kind::Named));
    stage.post(35_000, written("p1", Kind::Plain));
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

#[test]
fn named_texts_get_a_round_each_and_plain_texts_that_waited_together_share_one() {
    // 一直聊到第 40 秒，其间来四条文字；冷下来以后开。点名的一条一轮、照交来的先后（施工 LV-36）；普通的等在一起的合成一轮
    // （施工 LV-70，原来也是一条一轮）。第 5 秒来的那一条等了四十多秒也照样回。
    let run = |kind: Kind, reason: Reason| {
        let mut stage = Stage::new(4).player().backend(200, 1_000, 1);
        chat(&mut stage, 0, 40_000, 3_000);
        for at in [5_000, 15_000, 25_000, 35_000] {
            stage.post(at, written(&format!("p{at}"), kind.clone()));
        }
        stage.until(120_000);
        stage
            .starts()
            .into_iter()
            .filter(|(_, start)| start.reason == reason)
            .map(|(_, start)| start.lines)
            .collect::<Vec<Vec<String>>>()
    };
    let posts = ["p5000", "p15000", "p25000", "p35000"];
    assert_eq!(
        run(Kind::Named, Reason::Named),
        posts.map(|id| vec![id.to_string()])
    );
    assert_eq!(
        run(Kind::Plain, Reason::Plain),
        [posts.map(String::from).to_vec()]
    );
}

#[test]
fn unsure_speech_gets_one_chance_after_two_seconds_and_not_again_within_20_or_60() {
    let run = |mode: Mode, second: u64| {
        let mut stage = Stage::new(5).player().backend(200, 1_000, 1);
        stage.at(0, Event::Mode(mode));
        stage.at(0, Event::Onset { at: 0 });
        stage.at(1_000, Event::Quiet { at: 1_000 });
        stage.at(1_100, judged("u1", To::Unsure, 1_000));
        stage.at(second, Event::Onset { at: second });
        stage.at(second + 1_000, Event::Quiet { at: second + 1_000 });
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
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, judged("u1", To::Unsure, 1_000));
    stage.at(2_500, Event::Onset { at: 2_500 });
    stage.at(3_500, Event::Quiet { at: 3_500 });
    stage.at(3_600, judged("o1", To::Other, 3_500));
    stage.until(20_000);
    assert!(stage.starts().is_empty());
}

#[test]
fn a_long_silence_starts_a_round_after_40_or_90_seconds() {
    let mut stage = Stage::new(6);
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.until(40_999);
    assert!(stage.starts().is_empty());
    stage.until(41_000);
    assert_eq!(reasons(&stage), [(41_000, Reason::Silence)]);
    let mut stage = Stage::new(6);
    stage.at(0, Event::Mode(Mode::Cautious));
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    // 文字来了、宿主没写出来（施工 LV-36；施工 LV-70 起请了还没说的时候安静了很久也不开，所以这里撤掉）：不开轮，「安静了
    // 很久」照样从它来的时刻算。
    stage.at(30_000, written("p1", Kind::Plain));
    stage.at(30_000, withdraw("p1"));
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
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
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
    stage.at(1_000, Event::Onset { at: 1_000 });
    stage.at(1_300, Event::Quiet { at: 1_300 });
    stage.at(1_400, to_ai("l2", 1_300));
    assert_eq!(
        stage.find(|action| matches!(action, Action::Merge { .. })),
        [(
            1_400,
            Action::Merge {
                round: 1,
                line: "l2".to_string(),
                quiet: false,
            }
        )]
    );
    assert_eq!(stage.starts().len(), 1, "同一时刻只有一轮");
    let how = Took::In;
    stage.at(1_410, Event::Took { round: 1, how });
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

/// 甲在 0 到 1000 毫秒说了一句话（不是对 AI 说的，1100 判断到了；施工 LV-70 起请普通的要等它），之后没有别的声音：交回舞
/// 台。人声结束在 1000，静够在 2500。
fn spoke_once() -> Stage {
    let mut stage = Stage::new(9).player().backend(200, 1_000, 1);
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, judged("o1", To::Other, 1_000));
    stage
}

#[test]
fn a_named_or_plain_text_waits_until_the_voice_has_been_quiet_for_1500_ms() {
    for (kind, reason) in [(Kind::Named, Reason::Named), (Kind::Plain, Reason::Plain)] {
        let mut stage = spoke_once();
        stage.post(1_200, written("t1", kind));
        stage.until(2_000);
        assert!(stage.starts().is_empty(), "人声结束 1000 毫秒：不开始");
        stage.until(2_499);
        assert!(stage.starts().is_empty());
        stage.until(2_500);
        let starts = stage.starts();
        assert_eq!(starts.len(), 1);
        assert_eq!((starts[0].0, starts[0].1.reason), (2_500, reason));
    }
}

#[test]
fn a_voice_that_starts_again_before_the_settle_time_restarts_the_wait() {
    let mut stage = spoke_once();
    stage.post(1_200, written("n1", Kind::Named));
    stage.until(1_999);
    stage.at(2_000, Event::Onset { at: 2_000 });
    stage.until(5_000);
    assert!(stage.starts().is_empty(), "人在说话：不开始");
    stage.at(5_000, Event::Quiet { at: 5_000 });
    stage.until(6_499);
    assert!(stage.starts().is_empty(), "这一段说完才算起，没静够");
    stage.until(6_500);
    let starts = stage.starts();
    assert_eq!(starts.len(), 1);
    assert_eq!((starts[0].0, starts[0].1.reason), (6_500, Reason::Named));
}

#[test]
fn the_paid_20_second_cap_overrides_a_hot_chat_but_not_the_settle_time() {
    // 一直聊到第 18 秒，付费的文字 1 秒来，聊得正热时等着；第 20 到 20.5 秒人又说了一句（没判断出对谁），
    // 第 21 秒付费的 20 秒上限到了，但人声才结束 500 毫秒：不开始；静够了（第 22 秒）才开始，那时仍然聊得正热。
    let mut stage = Stage::new(2).player().backend(200, 1_000, 1);
    chat(&mut stage, 0, 18_000, 3_000);
    stage.plan_post(1_000, paid("m1", &["阿青"]));
    stage.plan(20_000, Event::Onset { at: 20_000 });
    stage.plan(20_500, Event::Quiet { at: 20_500 });
    stage.until(21_999);
    assert!(
        stage
            .starts()
            .iter()
            .all(|(_, start)| start.reason != Reason::Paid),
        "到了 20 秒也不能在人声刚结束 500 毫秒时开始"
    );
    stage.until(22_000);
    let paid_start = stage
        .starts()
        .into_iter()
        .find(|(_, start)| start.reason == Reason::Paid)
        .expect("the paid text starts once the voice has settled");
    assert_eq!(paid_start.0, 22_000);
    assert!(paid_start.1.situation.hot);
}

#[test]
fn text_rounds_start_at_once_when_there_never_was_a_voice() {
    for kind in [
        Kind::Plain,
        Kind::Named,
        Kind::Paid { words: Vec::new() },
        Kind::Owner,
    ] {
        let reason = match kind {
            Kind::Plain => Reason::Plain,
            Kind::Named => Reason::Named,
            Kind::Paid { .. } => Reason::Paid,
            Kind::Owner => Reason::Owner,
        };
        let mut stage = Stage::new(10).player().backend(200, 1_000, 1);
        stage.post(100, written("t1", kind));
        assert_eq!(reasons(&stage), [(100, reason)]);
    }
}

#[test]
fn speaking_to_the_ai_is_not_held_back_by_the_settle_time() {
    let mut stage = Stage::new(11).player().backend(200, 1_000, 1);
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, to_ai("l1", 1_000));
    assert_eq!(reasons(&stage), [(1_100, Reason::Addressed)]);
}

#[test]
fn the_deadline_names_the_moment_the_voice_has_been_quiet_long_enough() {
    // 只差「静够」这一个条件：点名的文字等着，没有聊得正热，没有一轮在跑。
    let mut floor = Floor::new(FloorConfig::default(), 1);
    floor.handle(0, Event::Onset { at: 0 });
    floor.handle(500, written("n1", Kind::Named));
    floor.handle(500, ready("n1"));
    floor.handle(1_000, Event::Quiet { at: 1_000 });
    assert_eq!(
        floor.deadline(),
        Some(1_000 + FloorConfig::default().settle)
    );
    assert_eq!(floor.deadline(), Some(2_500));
    let actions = floor.handle(2_500, Event::Tick);
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, Action::Start(_)))
    );
}

#[test]
fn the_name_making_up_round_waits_for_the_voice_too() {
    // 第一轮（付费）0 毫秒开始、两句播到 2200；第 2100 到 2500 毫秒人说了一句（只压低，没停）。
    // 补上名字的那一轮要等到人声结束 1500 毫秒以后（4000），不是人声一结束就开始（2500）。
    let mut stage =
        Stage::new(12)
            .player()
            .backend(200, 1_000, 2)
            .texts(&["谢谢老板", "破费了", "阿青", "嗯"]);
    stage.post(0, paid("m1", &["阿青"]));
    stage.at(2_100, Event::Onset { at: 2_100 });
    stage.at(2_500, Event::Quiet { at: 2_500 });
    stage.until(3_999);
    assert_eq!(stage.starts().len(), 1);
    stage.until(4_000);
    let starts = stage.starts();
    assert_eq!(starts.len(), 2);
    assert_eq!((starts[1].0, starts[1].1.reason), (4_000, Reason::Thanks));
}

/// 施工 LV-55：自己开口的两种轮关着时（语音助手「叫唤醒词才听」），安静多久、听到不确定的话都不开始；对 AI 说的照常开；
/// 打开以后安静了很久又照常开始。
#[test]
fn with_proactive_rounds_off_only_speech_meant_for_the_ai_starts_a_round() {
    let mut stage = Stage::new(5).player().backend(200, 1_000, 1);
    stage.at(0, Event::Proactive { on: false });
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, judged("u1", To::Unsure, 1_000));
    stage.until(200_000);
    assert!(stage.starts().is_empty(), "{:?}", reasons(&stage));
    stage.at(200_000, Event::Onset { at: 200_000 });
    stage.at(201_000, Event::Quiet { at: 201_000 });
    stage.at(201_100, to_ai("a1", 201_000));
    stage.until(260_000);
    assert_eq!(reasons(&stage).len(), 1);
    assert_eq!(reasons(&stage)[0].1, Reason::Addressed);
    stage.at(260_000, Event::Proactive { on: true });
    stage.until(400_000);
    assert!(
        reasons(&stage)
            .iter()
            .any(|(_, reason)| *reason == Reason::Silence),
        "{:?}",
        reasons(&stage)
    );
}

mod doubled;
