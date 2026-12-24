//! 施工 LV-47 甲节：被人声打断的轮留着、等那句话的结果、照平常的条件接着说；例外的几种照旧作废。

use crate::floor::stage::{Stage, judged, paid, sentence, to_ai, written};
use crate::{Action, Event, FloorConfig, Kind, Reached, Reason, To, What};

/// 普通文字 t1 一轮：三句各 2 秒，后端说完了。`plain_after`、`give_way`（施工 LV-70）是 0（离 AI 说完不用等、不用先让主播，只看
/// 这一步的规则）。交回舞台和第一句开播的时间。
fn plain_speaking(seed: u64) -> (Stage, u64) {
    let config = FloorConfig {
        plain_after: 0,
        give_way: 0,
        ..FloorConfig::default()
    };
    let mut stage = Stage::with(config, seed).player();
    stage.post(0, written("t1", Kind::Plain));
    stage.at(10, sentence(1, 1, 2_000));
    stage.at(11, sentence(1, 2, 2_000));
    stage.at(12, sentence(1, 3, 2_000));
    stage.at(20, Event::RoundEnded { round: 1 });
    let first = stage.plays()[0].0;
    (stage, first)
}

/// 第 2 句播到一半有人开口说 2 秒（施工 LV-62：开口就停下第 2 句，攒够 800 毫秒时留着这一轮）：交回开口和人声结束的时刻。
fn interrupt(stage: &mut Stage, first: u64) -> (u64, u64) {
    let onset = first + 2_500;
    stage.at(onset, Event::Onset { at: onset });
    stage.until(onset + 800);
    let quiet = onset + 2_000;
    stage.at(quiet, Event::Quiet { at: quiet });
    (onset, quiet)
}

fn ids(stage: &Stage) -> Vec<u64> {
    stage.plays().iter().map(|(_, id)| *id).collect()
}

fn resumes(stage: &Stage) -> Vec<u64> {
    stage
        .find(|action| matches!(action, Action::Resume { .. }))
        .iter()
        .map(|(at, _)| *at)
        .collect()
}

fn interrupts(stage: &Stage) -> Vec<Action> {
    stage
        .find(|action| matches!(action, Action::Interrupt { .. }))
        .into_iter()
        .map(|(_, action)| action)
        .collect()
}

/// 留着的文字单位回到它那一类队的最前面：后面已经好了的普通文字不越过它；它播完了才开下一个。
#[test]
fn a_parked_text_unit_goes_back_to_the_head_of_its_queue() {
    let (mut stage, first) = plain_speaking(1);
    stage.post(100, written("t2", Kind::Plain));
    let (onset, quiet) = interrupt(&mut stage, first);
    assert_eq!(
        stage.find(|action| matches!(action, Action::Hold { .. } | Action::Park { .. })),
        [
            (onset, Action::Hold { id: 2 }),
            (onset + 800, Action::Park { round: 1 })
        ]
    );
    assert!(interrupts(&stage).is_empty(), "不打断那一轮");
    assert_eq!(stage.floor.held().parked, 1);
    stage.until(quiet + 30_000);
    assert_eq!(
        resumes(&stage),
        [quiet + 3_000],
        "那句话一直没有判断：等 3 秒"
    );
    let starts: Vec<(u64, Vec<String>)> = stage
        .starts()
        .into_iter()
        .map(|(at, start)| (at, start.lines))
        .collect();
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[1].1, ["t2"]);
    let finished = stage
        .notes()
        .into_iter()
        .find(|(_, note)| note.what == What::Finish(1))
        .map(|(at, _)| at);
    assert!(
        finished.is_some_and(|at| at <= starts[1].0),
        "t1 播完了才开 t2"
    );
    assert_eq!(ids(&stage), [1, 2, 2, 3], "从被打断的那一句的头接着说");
}

/// 那句话的判断到了（不是对 AI 说的）：不再等满 3 秒，照平常的条件（人声静够 1.5 秒）接着说。
#[test]
fn a_judgement_that_arrives_early_lets_it_resume_after_the_usual_settle() {
    let (mut stage, first) = plain_speaking(2);
    let (_, quiet) = interrupt(&mut stage, first);
    stage.at(quiet + 300, judged("l1", To::Other, quiet));
    stage.until(quiet + 20_000);
    assert_eq!(resumes(&stage), [quiet + 1_500]);
    assert_eq!(ids(&stage), [1, 2, 2, 3]);
}

/// 判断到以前、人声刚停的时候不开任何别的轮，也不请宿主写：付费文字也等那句话的结果。施工 LV-70：留着的说完了才请付费的（原来
/// 付费的先写好了，一到时候就插在留着的前面）。
#[test]
fn nothing_else_starts_while_waiting_for_the_judgement() {
    let (mut stage, first) = plain_speaking(3);
    let (onset, quiet) = interrupt(&mut stage, first);
    stage.post(onset + 900, paid("p1", &[]));
    stage.until(quiet + 2_999);
    assert_eq!(stage.starts().len(), 1, "只有 t1 那一轮");
    let asked = |stage: &Stage| {
        stage
            .find(|action| matches!(action, Action::Invite { ids } if ids == &["p1"]))
            .iter()
            .map(|(at, _)| *at)
            .collect::<Vec<_>>()
    };
    stage.until(quiet + 30_000);
    assert_eq!(resumes(&stage), [quiet + 3_000]);
    let finished = stage
        .notes()
        .into_iter()
        .find(|(_, note)| note.what == What::Finish(1))
        .map(|(at, _)| at)
        .unwrap();
    assert_eq!(asked(&stage), [finished], "t1 说完的那一刻才请");
    let starts = stage.starts();
    assert_eq!(starts.len(), 2);
    assert_eq!((starts[1].0, starts[1].1.reason), (finished, Reason::Paid));
}

/// 打断它的那句话是对 AI 说的：先为它开一轮回他，回完再接着说留着的。
#[test]
fn a_line_to_the_ai_is_answered_first_and_then_the_parked_round_resumes() {
    let (mut stage, first) = plain_speaking(4);
    let (_, quiet) = interrupt(&mut stage, first);
    stage.at(quiet + 300, to_ai("l1", quiet));
    let starts = stage.starts();
    assert_eq!(
        (starts[1].0, starts[1].1.reason),
        (quiet + 300, Reason::Addressed)
    );
    stage.at(quiet + 400, sentence(2, 10, 1_000));
    stage.at(quiet + 410, Event::RoundEnded { round: 2 });
    stage.until(quiet + 30_000);
    assert_eq!(ids(&stage), [1, 2, 10, 2, 3]);
    let resumed = resumes(&stage);
    let finished = stage
        .notes()
        .into_iter()
        .find(|(_, note)| note.what == What::Finish(2))
        .map(|(at, _)| at);
    assert_eq!(resumed.len(), 1);
    assert!(finished.is_some_and(|at| at <= resumed[0]));
}

/// 接着说的时候又被打断：同样留着，再接着说，不限次数。
#[test]
fn a_resumed_round_interrupted_again_is_parked_again() {
    let (mut stage, first) = plain_speaking(5);
    let (_, quiet) = interrupt(&mut stage, first);
    stage.until(quiet + 3_000);
    let replay = stage.plays()[2].0;
    let onset = replay + 500;
    stage.at(onset, Event::Onset { at: onset });
    stage.until(onset + 800);
    stage.at(onset + 1_500, Event::Quiet { at: onset + 1_500 });
    stage.until(onset + 30_000);
    assert_eq!(
        stage
            .find(|action| matches!(action, Action::Park { round: 1 }))
            .len(),
        2
    );
    assert_eq!(resumes(&stage).len(), 2);
    assert_eq!(ids(&stage), [1, 2, 2, 2, 3]);
    assert!(interrupts(&stage).is_empty());
}

/// 「让它停」、换会话、收住：留着的轮照旧作废，交「打断这一轮」，听到了哪里是完整播完的那几句；之后不接着说。
#[test]
fn hush_switch_and_cancel_drop_the_parked_round() {
    let drops = |event: Event| {
        let (mut stage, first) = plain_speaking(6);
        let (_, quiet) = interrupt(&mut stage, first);
        stage.at(quiet + 100, event);
        stage.until(quiet + 30_000);
        assert!(resumes(&stage).is_empty());
        assert_eq!(stage.floor.held().parked, 0);
        interrupts(&stage)
    };
    let expected = [Action::Interrupt {
        round: 1,
        reached: Reached {
            done: vec![1],
            cut: None,
        },
    }];
    assert_eq!(drops(Event::Hush), expected);
    assert_eq!(
        drops(Event::Switch {
            plain_after: None,
            speak_max: None
        }),
        expected
    );
    assert_eq!(drops(Event::Cancel { round: 1 }), expected);
}

/// 安静了很久主动开口的一轮、不确定是对谁说的那一轮：被人声打断照旧作废。
#[test]
fn silence_and_unsure_rounds_are_still_dropped() {
    // 安静了很久：起来 40 秒没有任何声音。
    let mut stage = Stage::new(7).player();
    stage.at(0, Event::Tick);
    stage.until(40_000);
    assert_eq!(stage.starts()[0].1.reason, Reason::Silence);
    stage.at(40_010, sentence(1, 1, 3_000));
    stage.until(40_100);
    stage.at(41_000, Event::Onset { at: 41_000 });
    stage.until(41_800);
    assert_eq!(interrupts(&stage).len(), 1);
    assert!(!stage.noted(What::Park(1)));
    // 不确定：一句不确定的话，2 秒以后开轮。
    let mut stage = Stage::new(8).player();
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, judged("l1", To::Unsure, 1_000));
    stage.until(3_000);
    assert_eq!(stage.starts()[0].1.reason, Reason::Unsure);
    stage.at(3_010, sentence(1, 1, 3_000));
    stage.until(3_100);
    stage.at(4_000, Event::Onset { at: 4_000 });
    stage.until(4_800);
    assert_eq!(interrupts(&stage).len(), 1);
    assert!(!stage.noted(What::Park(1)));
}

/// 留着的轮后端说完了，被打断的那一句又让它播完了（排着的空了）：就地收尾，不用接着说。施工 LV-62：原来是第 1 句播了
/// 1 秒时开口、攒够 800 毫秒时剩 200 毫秒让它播完；现在开口就停，攒够时那一句已经放回去了，要「让它播完」只剩一条路：第 1 句
/// 被短的一声停过、重播时只压低（丙），重播到还剩 200 毫秒时攒够 800 毫秒。
#[test]
fn a_parked_round_with_nothing_left_finishes_where_it_is() {
    let mut stage = Stage::new(9).player();
    stage.post(0, written("t1", Kind::Plain));
    stage.at(10, sentence(1, 1, 2_000));
    stage.at(20, Event::RoundEnded { round: 1 });
    let first = stage.plays()[0].0;
    stage.at(first + 300, Event::Onset { at: first + 300 });
    stage.at(first + 500, Event::Quiet { at: first + 500 });
    stage.until(first + 800);
    assert_eq!(ids(&stage), [1, 1]);
    let replay = first + 800;
    let onset = replay + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    stage.until(onset + 800);
    assert!(stage.noted(What::LetFinish(1)));
    assert!(stage.noted(What::Park(1)));
    stage.until(replay + 2_000);
    assert!(stage.noted(What::Finish(1)));
    assert!(resumes(&stage).is_empty());
    assert_eq!(stage.floor.held().parked, 0);
}

/// 有没说完的：正在跑的一轮、留着的轮、队里的单位都算；什么都没有的不算。
#[test]
fn unspoken_counts_rounds_parked_rounds_and_queued_units() {
    let mut stage = Stage::new(10).player();
    assert!(!stage.floor.unspoken());
    stage.at(0, written("t1", Kind::Plain));
    assert!(stage.floor.unspoken(), "排着的单位（还没好）");
    let (mut stage, first) = plain_speaking(11);
    assert!(stage.floor.unspoken());
    let (_, quiet) = interrupt(&mut stage, first);
    assert!(stage.floor.unspoken(), "留着的轮");
    stage.until(quiet + 30_000);
    assert!(!stage.floor.unspoken(), "都说完了");
}

/// 施工 LV-69：没有在播、留着一轮的时候打开「对它说」：留着的作废（听到了哪里是完整播完的那几句），之后不再接着说。
#[test]
fn turning_address_on_drops_the_parked_round_even_when_nothing_is_playing() {
    let (mut stage, first) = plain_speaking(12);
    let (_, quiet) = interrupt(&mut stage, first);
    let pressed = quiet + 100;
    stage.at(pressed, Event::Address { on: true });
    assert_eq!(
        stage.find(|action| matches!(action, Action::Interrupt { .. })),
        [(
            pressed,
            Action::Interrupt {
                round: 1,
                reached: Reached {
                    done: vec![1],
                    cut: None,
                },
            }
        )]
    );
    assert_eq!(stage.floor.held().parked, 0);
    stage.until(quiet + 60_000);
    assert!(resumes(&stage).is_empty());
    assert_eq!(ids(&stage), [1, 2], "被停下的第 2 句不再说");
}
