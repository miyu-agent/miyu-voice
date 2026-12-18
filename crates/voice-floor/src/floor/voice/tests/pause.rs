//! 施工单 LV-6 第二节乙：照「真正有人声的时间」算 `cut_after`（默认 800 毫秒，2026-12-15 从 700 改的）；人声的时刻用事件带的
//! 真实时刻。

use super::{speaking, stops};
use crate::floor::stage::{Stage, sentence, to_ai, written};
use crate::{Action, Event, Floor, FloorConfig, Kind, Odd, Row, What, Why};

/// 人声打断的时刻：施工 LV-47 起人对 AI 说话的轮被人声打断时留着（`Park`），不再交 `Interrupt`。
fn interrupts(stage: &Stage) -> Vec<u64> {
    stage
        .find(|action| matches!(action, Action::Interrupt { .. } | Action::Park { .. }))
        .iter()
        .map(|(at, _)| *at)
        .collect()
}

#[test]
fn a_400_ms_blip_whose_end_arrives_late_only_ducks() {
    // 第 1 句播着时进来 400 毫秒的一声：开口的消息晚 300 毫秒到，停顿的消息在开口后 600 毫秒到，结束的消息在开口后 1000
    // 毫秒才到。施工 LV-62：开口的消息到时这一句还剩 500 毫秒以上的，开口就停（`onset/tests.rs`）；这里照旧压低的，要开口的
    // 消息到时只剩不到 500 毫秒：原来是还剩 1500 毫秒时开口，改成还剩 700 毫秒（消息到时剩 400 毫秒）。
    let (mut stage, first) = speaking(1);
    let onset = first + 1_300;
    stage.at(onset + 300, Event::Onset { at: onset });
    stage.at(onset + 600, Event::Pause { at: onset + 400 });
    stage.until(onset + 999);
    assert_eq!(stops(&stage), 0);
    assert!(
        stage.find(|action| *action == Action::Unduck).is_empty(),
        "a pause does not restore the volume"
    );
    stage.at(onset + 1_000, Event::Quiet { at: onset + 400 });
    stage.until(onset + 10_000);
    assert_eq!(
        stage.find(|action| matches!(action, Action::Duck | Action::Unduck)),
        [(onset + 300, Action::Duck), (onset + 1_000, Action::Unduck)]
    );
    assert!(interrupts(&stage).is_empty());
    let ids: Vec<u64> = stage.plays().iter().map(|(_, id)| *id).collect();
    assert_eq!(ids, [1, 2, 3]);
    // 恢复音量记的是人声从开口到结束多久（真实的 400），不是消息隔了多久。
    assert!(
        stage
            .notes()
            .iter()
            .any(|(_, note)| note.what == What::Unduck && note.waited == 400)
    );
}

#[test]
fn a_hum_a_pause_and_then_talking_cuts_when_800_ms_of_voice_add_up() {
    // 「嗯」200 毫秒、停 300 毫秒、再接着说：攒到 800 毫秒（开口后 1100 毫秒）的那一刻打断。
    let (mut stage, first) = speaking(1);
    let onset = first + 100;
    stage.at(onset + 300, Event::Onset { at: onset });
    stage.at(onset + 400, Event::Pause { at: onset + 200 });
    // 施工 LV-62：开口的消息一到就停下第 1 句（不压低），之后不再停。
    assert_eq!(stops(&stage), 1);
    // 停着的时候不到点：开口后 800 毫秒不留着。
    stage.until(onset + 799);
    assert!(interrupts(&stage).is_empty());
    assert!(
        stage
            .floor
            .deadline()
            .is_none_or(|due| due >= first + 2_000),
        "no cut is due while paused: {:?}",
        stage.floor.deadline()
    );
    stage.at(onset + 800, Event::Resume { at: onset + 500 });
    // 到点的时刻是「这一截的开始，加上还差多少」：500 + (800 - 200)。
    assert_eq!(stage.floor.deadline(), Some(onset + 1_100));
    stage.until(onset + 1_099);
    assert!(interrupts(&stage).is_empty());
    stage.until(onset + 1_100);
    assert_eq!(stops(&stage), 1, "留着时不再停");
    assert_eq!(interrupts(&stage), [onset + 1_100]);
    assert!(stage.notes().iter().any(|(at, note)| *at == onset + 1_100
        && note.what == What::Park(1)
        && note.why == Why::Persisted
        && note.waited == 800));
}

#[test]
fn a_resume_that_arrives_after_the_cut_was_due_cuts_at_once() {
    let (mut stage, first) = speaking(1);
    let onset = first + 100;
    stage.at(onset + 300, Event::Onset { at: onset });
    stage.at(onset + 650, Event::Pause { at: onset + 600 });
    // 600 + 200 就够了，可是接着说的消息在开口后 1200 毫秒才到：一到就停。
    stage.at(onset + 1_200, Event::Resume { at: onset + 700 });
    assert_eq!(interrupts(&stage), [onset + 1_200]);
}

#[test]
fn a_time_later_than_now_counts_as_now() {
    let (mut stage, first) = speaking(1);
    let onset = first + 100;
    stage.at(onset, Event::Onset { at: onset + 50 });
    stage.until(onset + 800);
    assert_eq!(interrupts(&stage), [onset + 800]);
}

#[test]
fn the_reply_gap_counts_from_the_real_end_of_the_voice() {
    // 人声 0～1000 毫秒，结束的消息在 1600 才到：回答的第一句离真实的结束已经过了 600 毫秒，句子一到就播。
    let mut stage = Stage::new(1).player();
    stage.at(300, Event::Onset { at: 0 });
    stage.at(1_600, Event::Quiet { at: 1_000 });
    stage.at(1_700, to_ai("l1", 1_000));
    stage.at(1_750, sentence(1, 1, 1_000));
    assert_eq!(stage.plays(), [(1_750, 1)]);
    assert!(
        stage
            .notes()
            .iter()
            .any(|(_, note)| note.what == What::Play(1)
                && note.why == Why::Row(Row::Reply)
                && note.waited == 750)
    );
    // 结束得晚一些的：照样在真实的结束以后 200～600 毫秒播。
    let mut later = Stage::new(1).player();
    later.at(300, Event::Onset { at: 0 });
    later.at(1_600, Event::Quiet { at: 1_500 });
    later.at(1_610, to_ai("l1", 1_500));
    later.at(1_620, sentence(1, 1, 1_000));
    later.until(5_000);
    let plays = later.plays();
    assert!((1_700..=2_100).contains(&plays[0].0), "{plays:?}");
}

#[test]
fn text_waits_for_the_voice_to_settle_from_its_real_end() {
    let mut stage = Stage::new(1).player();
    stage.at(300, Event::Onset { at: 0 });
    stage.at(1_600, Event::Quiet { at: 1_000 });
    stage.post(1_700, written("n1", Kind::Named));
    stage.until(10_000);
    // 1000 + 1500，不是消息到的 1600 + 1500。
    assert_eq!(stage.starts()[0].0, 2_500);
}

#[test]
fn long_voice_while_preparing_counts_from_the_onset_with_the_pauses() {
    // 准备时人声开口 8 秒，句子过期：中间停着的时间也算（攒的人声只有 900 毫秒）。
    let mut stage = Stage::new(5).player();
    stage.at(0, to_ai("l1", 0));
    stage.at(100, Event::Onset { at: 100 });
    stage.at(300, sentence(1, 1, 1_000));
    stage.at(1_200, Event::Pause { at: 1_000 });
    stage.until(8_099);
    assert!(
        stage
            .find(|action| matches!(action, Action::Unsaid { .. }))
            .is_empty()
    );
    stage.until(8_100);
    assert_eq!(
        stage.find(|action| matches!(action, Action::Unsaid { .. })),
        [(8_100, Action::Unsaid { ids: vec![1] })]
    );
}

#[test]
fn pauses_and_resumes_out_of_place_are_ignored_and_noted() {
    let mut floor = Floor::new(FloorConfig::default(), 1);
    let odd = |actions: Vec<Action>| -> Vec<Odd> {
        actions
            .into_iter()
            .filter_map(|action| match action {
                Action::Log(note) if note.what == What::Ignore => match note.why {
                    Why::Odd(odd) => Some(odd),
                    _ => None,
                },
                _ => None,
            })
            .collect()
    };
    assert_eq!(
        odd(floor.handle(0, Event::Pause { at: 0 })),
        [Odd::PauseWithoutOnset]
    );
    assert_eq!(
        odd(floor.handle(10, Event::Resume { at: 10 })),
        [Odd::ResumeWithoutOnset]
    );
    assert!(odd(floor.handle(20, Event::Onset { at: 20 })).is_empty());
    assert_eq!(
        odd(floor.handle(30, Event::Resume { at: 30 })),
        [Odd::ResumeWithoutPause]
    );
    assert!(odd(floor.handle(40, Event::Pause { at: 40 })).is_empty());
    assert_eq!(
        odd(floor.handle(50, Event::Pause { at: 50 })),
        [Odd::DoublePause]
    );
    assert!(odd(floor.handle(60, Event::Resume { at: 60 })).is_empty());
    assert!(odd(floor.handle(70, Event::Quiet { at: 70 })).is_empty());
}

#[test]
fn times_that_arrive_out_of_order_never_go_back() {
    // 接着说带的时刻比停顿的还早：从停顿的地方算这一截。攒了 400，还差 400：到点在 400 + 400。
    let (mut stage, first) = speaking(1);
    let onset = first + 100;
    stage.at(onset + 300, Event::Onset { at: onset });
    stage.at(onset + 420, Event::Pause { at: onset + 400 });
    stage.at(onset + 430, Event::Resume { at: onset + 350 });
    assert_eq!(stage.floor.deadline(), Some(onset + 800));
    // 结束带的时刻比停顿的还早：人声结束记在停顿的地方，回答的间隔从那里算。
    let mut stage = Stage::new(1).player();
    stage.at(300, Event::Onset { at: 0 });
    stage.at(1_000, Event::Pause { at: 900 });
    stage.at(1_200, Event::Quiet { at: 800 });
    stage.at(1_300, to_ai("l1", 900));
    stage.at(2_000, sentence(1, 1, 1_000));
    assert!(
        stage
            .notes()
            .iter()
            .any(|(_, note)| note.what == What::Play(1)
                && note.why == Why::Row(Row::Reply)
                && note.waited == 1_100)
    );
    // 没有开口的结束带着更早的时刻：人声结束的时刻不往回走，文字照旧等到 1000 + 1500。
    let mut stage = Stage::new(1).player();
    stage.at(300, Event::Onset { at: 0 });
    stage.at(1_600, Event::Quiet { at: 1_000 });
    stage.at(1_650, Event::Quiet { at: 200 });
    stage.post(1_700, written("n1", Kind::Named));
    stage.until(10_000);
    assert_eq!(stage.starts()[0].0, 2_500);
}
