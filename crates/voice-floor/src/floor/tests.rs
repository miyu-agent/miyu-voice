//! 施工单 LV-3 第六节：同一个种子、同一份剧本动作完全相同；每个开始一轮、每个停下都有记一笔，里面有原因；
//! 一万条文字、一万个句子灌进来以后留着的不超过上限；`deadline()` 总是晚于现在；五个状态。

use super::stage::{Stage, follow, paid, ready, sentence, to_ai, written};
use crate::{
    Action, DONE_MAX, Event, Floor, FloorConfig, Kind, POSTS_MAX, QUEUE_MAX, State, What, Why,
};

/// 一份把几种事情都用上的剧本，交回所有动作。
fn script(seed: u64) -> Vec<(u64, Action)> {
    let mut stage = Stage::new(seed).player().backend(300, 1_500, 3);
    stage.at(0, Event::Onset { at: 0 });
    stage.at(800, Event::Quiet { at: 800 });
    stage.at(900, to_ai("l1", 800));
    stage.at(2_000, Event::Onset { at: 2_000 });
    stage.at(3_500, Event::Quiet { at: 3_500 });
    stage.at(3_600, to_ai("l2", 3_500));
    stage.post(4_000, written("p1", Kind::Plain));
    stage.post(4_500, paid("m1", &["阿青"]));
    stage.at(6_000, Event::Hush);
    stage.post(12_000, written("n1", Kind::Named));
    stage.until(120_000);
    stage.actions
}

#[test]
fn the_same_seed_and_script_give_exactly_the_same_actions() {
    let a = script(11);
    let b = script(11);
    assert_eq!(a, b);
    assert_eq!(format!("{a:?}").into_bytes(), format!("{b:?}").into_bytes());
    assert!(a.len() > 20);
    let plays = |actions: &[(u64, Action)]| {
        actions
            .iter()
            .filter(|(_, action)| matches!(action, Action::Play { .. }))
            .map(|(at, _)| *at)
            .collect::<Vec<u64>>()
    };
    let differs = (12..40).any(|seed| plays(&script(seed)) != plays(&a));
    assert!(differs, "换了种子，间隔应当跟着变");
}

#[test]
fn every_start_and_every_stop_is_noted_with_a_reason() {
    for seed in 0..50 {
        let actions = script(seed);
        let mut starts = 0;
        for (index, (_, action)) in actions.iter().enumerate() {
            let next = actions.get(index + 1).map(|(_, action)| action);
            match action {
                Action::Start(start) => {
                    starts += 1;
                    assert!(
                        matches!(next, Some(Action::Log(note)) if note.what == What::Start(start.round) && matches!(note.why, Why::Rule(reason) if reason == start.reason)),
                        "seed {seed}: {next:?}"
                    );
                }
                Action::Stop => assert!(
                    matches!(next, Some(Action::Log(note)) if note.what == What::Stop && matches!(note.why, Why::Hush | Why::Persisted | Why::AddressOn)),
                    "seed {seed}: {next:?}"
                ),
                Action::Interrupt { round, .. } => assert!(
                    matches!(next, Some(Action::Log(note)) if note.what == What::Interrupt(*round)),
                    "seed {seed}: {next:?}"
                ),
                Action::Play { id } => assert!(
                    matches!(next, Some(Action::Log(note)) if note.what == What::Play(*id) && matches!(note.why, Why::Row(_))),
                    "seed {seed}: {next:?}"
                ),
                _ => {}
            }
        }
        assert!(starts >= 3, "seed {seed}");
        assert!(actions.iter().any(|(_, action)| *action == Action::Stop));
    }
}

#[test]
fn ten_thousand_posts_and_sentences_stay_within_the_limits() {
    let mut floor = Floor::new(FloorConfig::default(), 1);
    // 一直有人在说：什么都开始不了，全都留着。
    floor.handle(0, Event::Onset { at: 0 });
    for index in 0..10_000_u64 {
        let id = format!("{index}");
        floor.handle(1, written(&format!("p{id}"), Kind::Plain));
        floor.handle(1, ready(&format!("p{id}")));
        floor.handle(1, written(&format!("n{id}"), Kind::Named));
        floor.handle(
            1,
            paid(
                &format!("m{id}"),
                &["一", "二", "三", "四", "五", "六", "七", "八", "九", "十"],
            ),
        );
        floor.handle(1, ready(&format!("m{id}")));
        floor.handle(1, follow(&format!("n{id}+1"), Kind::Named));
        floor.handle(
            1,
            follow(&format!("m{id}+1"), Kind::Paid { words: Vec::new() }),
        );
    }
    // 第 1 种开始的一轮，交一万句。
    floor.handle(2, to_ai("l1", 2));
    for id in 0..10_000 {
        floor.handle(3, sentence(1, id, 1_000));
        floor.handle(3, to_ai(&format!("m{id}"), 3));
    }
    let held = floor.held();
    // 施工 LV-36：两类队各留 64 个（施工 LV-70 起文字先等着、不进队，把队塞满的是后续）；等着请的点名、付费各 64 条，普通的
    // 6 条。
    assert_eq!(
        held.waiting,
        2 * POSTS_MAX + FloorConfig::default().plain_max
    );
    assert_eq!(held.texts, POSTS_MAX);
    assert_eq!(held.paid, POSTS_MAX);
    assert_eq!(held.queued, QUEUE_MAX);
    assert_eq!(held.lines, DONE_MAX);
    assert!(held.recent <= crate::RECENT_MAX);
    // 付费的文字开始的一轮连着播 400 句、每句 1000 个字：记着的完整播完的句子、播出去的文字都有上限。
    let mut floor = Floor::new(FloorConfig::default(), 1);
    floor.handle(0, paid("m1", &["阿青"]));
    let mut actions = floor.handle(0, ready("m1"));
    let long = "好".repeat(1_000);
    let mut now = 0;
    for id in 0..400 {
        actions.extend(floor.handle(
            now,
            Event::Sentence(crate::Sentence {
                round: 1,
                id,
                text: long.clone(),
                duration: 1_000,
            }),
        ));
        let play = actions.iter().find_map(|action| match action {
            Action::Play { id } => Some(*id),
            _ => None,
        });
        let Some(playing) = play else {
            panic!("sentence {id} should play at once: {actions:?}");
        };
        now += 1_000;
        actions = floor.handle(now, Event::PlayEnded { id: playing });
    }
    let held = floor.held();
    assert_eq!(held.done, DONE_MAX);
    assert_eq!(held.text, crate::SPOKEN_TEXT_MAX);
    assert_eq!(held.recent, crate::RECENT_MAX);
}

#[test]
fn the_deadline_is_always_later_than_now_and_nothing_due_is_left_behind() {
    // 直接驱动场控（不用舞台，写坏了也不会卡住）：每交一个事件以后，`deadline()` 晚于现在；同一时刻再交一个「到点了」
    // 什么都不做（到了时候的事都在这一次处理完了）。
    let mut floor = Floor::new(FloorConfig::default(), 3);
    let mut script: Vec<(u64, Event)> = vec![
        (0, Event::Onset { at: 0 }),
        (900, Event::Quiet { at: 900 }),
        (1_000, to_ai("l1", 900)),
        (1_100, sentence(1, 1, 1_500)),
        (1_150, sentence(1, 2, 1_500)),
        // 这一轮后端一直不报结束：超时的那一刻要连着做三件事（超时、收尾、开始等着的付费文字那一轮）。
        (1_300, written("p1", Kind::Plain)),
        (1_300, ready("p1")),
        (1_400, paid("m1", &["阿青"])),
        (1_400, ready("m1")),
        (2_000, Event::Onset { at: 2_000 }),
        (2_500, Event::Quiet { at: 2_500 }),
    ];
    script.sort_by_key(|(at, _)| *at);
    let mut events = script.into_iter().peekable();
    let mut now = 0;
    let mut handled = 0;
    while now < 200_000 {
        let next = events.peek().map(|(at, _)| *at);
        let due = floor.deadline();
        let (at, event) = match (next, due) {
            (Some(at), due) if due.is_none_or(|due| at <= due) => events.next().expect("peeked"),
            (_, Some(due)) => (due, Event::Tick),
            _ => break,
        };
        now = at;
        // 没有播放的回应：播的句子由场控按时长再多等 5 秒当作播完。
        floor.handle(now, event);
        if let Some(due) = floor.deadline() {
            assert!(due > now, "deadline {due} at {now}");
        }
        let again = floor.handle(now, Event::Tick);
        assert!(again.is_empty(), "at {now}: {again:?}");
        handled += 1;
        assert!(handled < 10_000);
    }
    assert!(handled > 10);
}

#[test]
fn the_five_states_show_up_in_order() {
    let mut stage = Stage::new(4).player();
    assert_eq!(stage.floor.state(), State::Quiet);
    stage.at(0, Event::Onset { at: 0 });
    assert_eq!(stage.floor.state(), State::Human);
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, to_ai("l1", 1_000));
    assert_eq!(stage.floor.state(), State::Preparing);
    stage.at(1_200, sentence(1, 1, 1_000));
    stage.until(1_700);
    assert_eq!(stage.floor.state(), State::Speaking);
    stage.at(1_800, Event::ToolStarted { round: 1 });
    stage.until(2_800);
    assert_eq!(stage.floor.state(), State::Working);
    stage.at(3_000, Event::RoundEnded { round: 1 });
    assert_eq!(stage.floor.state(), State::Quiet);
}
