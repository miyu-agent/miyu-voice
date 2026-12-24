//! 施工单 LV-3 第六节：用工具的时候、过期，以及后端和播放的事件不合常理时能自己恢复。

use crate::floor::stage::{Stage, sentence, to_ai, written};
use crate::{Action, Event, Kind, Mode, Odd, Reason, State, Why};

fn odd(stage: &Stage, odd: Odd) -> bool {
    stage
        .notes()
        .iter()
        .any(|(_, note)| note.why == Why::Odd(odd))
}

fn ids(stage: &Stage) -> Vec<u64> {
    stage.plays().iter().map(|(_, id)| *id).collect()
}

#[test]
fn while_working_people_can_talk_and_the_answer_waits_for_a_gap() {
    let mut stage = Stage::new(1).player();
    stage.at(0, to_ai("l1", 0));
    stage.at(100, sentence(1, 1, 1_000));
    stage.at(200, sentence(1, 2, 1_000));
    stage.at(300, Event::ToolStarted { round: 1 });
    stage.until(2_000);
    // 开始用工具以前交来的两句照常播完，然后是「AI 在做事」。
    assert_eq!(ids(&stage), [1, 2]);
    stage.until(2_200);
    assert_eq!(stage.floor.state(), State::Working);
    // 做事时有人说话：不压低、不打断；对 AI 说的话并进这一轮。
    stage.at(3_000, Event::Onset { at: 3_000 });
    stage.until(5_000);
    stage.at(5_000, Event::ToolReturned { round: 1 });
    stage.at(5_100, sentence(1, 3, 1_000));
    stage.until(6_000);
    assert!(
        stage
            .find(|action| matches!(
                action,
                Action::Duck | Action::Stop | Action::Interrupt { .. }
            ))
            .is_empty()
    );
    assert_eq!(ids(&stage), [1, 2], "工具回来以后的句子不在人声中播");
    stage.at(6_000, Event::Quiet { at: 6_000 });
    stage.at(6_050, to_ai("l2", 6_000));
    assert_eq!(
        stage.find(|action| matches!(action, Action::Merge { .. })),
        [(
            6_050,
            Action::Merge {
                round: 1,
                line: "l2".to_string(),
                quiet: false,
            }
        )]
    );
    stage.until(8_000);
    let plays = stage.plays();
    assert_eq!(ids(&stage), [1, 2, 3]);
    assert!((6_200..=6_600).contains(&plays[2].0), "{plays:?}");
}

#[test]
fn a_sentence_that_cannot_find_a_gap_for_8_seconds_expires() {
    let mut stage = Stage::new(2).player();
    stage.at(0, to_ai("l1", 0));
    stage.at(100, sentence(1, 1, 1_000));
    stage.at(300, Event::ToolStarted { round: 1 });
    stage.at(2_000, Event::Onset { at: 2_000 });
    stage.at(3_000, Event::ToolReturned { round: 1 });
    stage.at(3_100, sentence(1, 2, 1_000));
    stage.until(11_099);
    assert!(
        stage
            .find(|action| matches!(action, Action::Unsaid { .. }))
            .is_empty()
    );
    stage.until(11_100);
    assert_eq!(
        stage.find(|action| matches!(action, Action::Unsaid { .. })),
        [(11_100, Action::Unsaid { ids: vec![2] })]
    );
    stage.at(15_000, Event::Quiet { at: 15_000 });
    stage.until(20_000);
    assert_eq!(ids(&stage), [1]);
}

#[test]
fn sentences_queued_behind_a_long_one_of_the_same_round_do_not_expire() {
    let mut stage = Stage::new(3).player();
    stage.at(0, to_ai("l1", 0));
    stage.at(100, sentence(1, 1, 12_000));
    stage.at(200, sentence(1, 2, 1_000));
    stage.until(20_000);
    assert_eq!(ids(&stage), [1, 2]);
    assert!(
        stage
            .find(|action| matches!(action, Action::Unsaid { .. }))
            .is_empty()
    );
}

#[test]
fn backend_events_out_of_order_are_noted_and_ignored() {
    let mut stage = Stage::new(4).player();
    // 一轮没开始就来了句子、工具、结束。
    stage.at(0, sentence(7, 70, 1_000));
    stage.at(10, Event::RoundStarted { round: 7 });
    stage.at(20, Event::ToolStarted { round: 7 });
    stage.at(30, Event::RoundEnded { round: 7 });
    assert_eq!(
        stage.find(|action| matches!(action, Action::Unsaid { .. })),
        [(0, Action::Unsaid { ids: vec![70] })]
    );
    assert!(odd(&stage, Odd::NotThisRound));
    assert!(stage.plays().is_empty());
    assert_eq!(stage.floor.state(), State::Quiet);
    // 正常的一轮里：同一句来两次、没开始工具就回来了、结束两次。
    stage.at(1_000, to_ai("l1", 1_000));
    stage.at(1_100, sentence(1, 1, 1_000));
    stage.at(1_110, sentence(1, 1, 1_000));
    stage.at(1_120, Event::ToolReturned { round: 1 });
    stage.at(1_130, Event::RoundEnded { round: 1 });
    stage.at(1_140, Event::RoundEnded { round: 1 });
    assert!(odd(&stage, Odd::Duplicate));
    assert!(odd(&stage, Odd::NoTool));
    assert!(odd(&stage, Odd::AlreadyEnded));
    stage.until(5_000);
    assert_eq!(ids(&stage), [1]);
    assert_eq!(stage.floor.state(), State::Quiet);
}

#[test]
fn playback_events_out_of_order_are_noted_and_ignored() {
    let mut stage = Stage::new(5);
    stage.at(0, Event::PlayEnded { id: 9 });
    stage.at(10, Event::PlayStarted { id: 9 });
    assert!(odd(&stage, Odd::NotPlaying));
    stage.at(1_000, to_ai("l1", 1_000));
    stage.at(1_100, sentence(1, 1, 1_000));
    stage.at(1_100, Event::PlayStarted { id: 1 });
    stage.at(2_100, Event::PlayEnded { id: 1 });
    stage.at(2_200, Event::PlayEnded { id: 1 });
    assert!(odd(&stage, Odd::TwiceEnded));
    // 播完了一句没播过的：不当真，正在播的照旧，排在后面的第 3 句要等第 2 句真的播完才播。
    stage.at(3_000, sentence(1, 2, 2_000));
    stage.at(3_050, sentence(1, 3, 1_000));
    stage.at(3_100, Event::PlayEnded { id: 5 });
    assert_eq!(stage.floor.state(), State::Speaking);
    stage.until(4_999);
    assert_eq!(ids(&stage), [1, 2]);
    stage.at(5_000, Event::PlayEnded { id: 2 });
    assert_eq!(ids(&stage), [1, 2, 3]);
}

#[test]
fn a_round_with_no_events_for_60_seconds_is_taken_as_ended() {
    // 保守：「安静了很久」要 90 秒，第 60 秒收尾以后不会紧接着开始一轮。
    let mut stage = Stage::new(6).player();
    stage.at(0, Event::Mode(Mode::Cautious));
    stage.at(0, to_ai("l1", 0));
    stage.until(59_999);
    assert!(!odd(&stage, Odd::RoundTimeout));
    stage.until(60_000);
    assert!(odd(&stage, Odd::RoundTimeout));
    assert_eq!(stage.floor.state(), State::Quiet);
    // 之后的事照常：文字开始新的一轮，那一轮的句子照常播。
    stage.post(61_000, written("n1", Kind::Named));
    let starts = stage.starts();
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[1].1.reason, Reason::Named);
    stage.at(61_100, sentence(2, 1, 1_000));
    stage.until(70_000);
    assert_eq!(ids(&stage), [1]);
    // 一轮出了句子以后就再也不结束：同样到点当作结束。
    let mut stage = Stage::new(6).player();
    stage.at(0, Event::Mode(Mode::Cautious));
    stage.at(0, to_ai("l1", 0));
    stage.at(100, sentence(1, 1, 1_000));
    stage.until(62_000);
    assert!(odd(&stage, Odd::RoundTimeout));
    assert_eq!(stage.floor.state(), State::Quiet);
}

#[test]
fn a_player_that_never_reports_the_end_is_taken_as_done() {
    // 播放不报开始、也不报播完：按时长再等 5 秒当作播完，下一句照常播。
    let mut stage = Stage::new(7);
    stage.at(0, to_ai("l1", 0));
    stage.at(100, sentence(1, 1, 1_000));
    stage.at(200, sentence(1, 2, 1_000));
    stage.until(6_099);
    assert_eq!(ids(&stage), [1]);
    stage.until(6_100);
    assert!(odd(&stage, Odd::PlayTimeout));
    assert_eq!(ids(&stage), [1, 2]);
}

#[test]
fn time_going_backwards_is_noted_and_treated_as_the_last_time() {
    let mut stage = Stage::new(8);
    stage.at(5_000, Event::Onset { at: 5_000 });
    let actions = stage.floor.handle(4_000, Event::Quiet { at: 4_000 });
    assert!(
        actions.iter().any(
            |action| matches!(action, Action::Log(note) if note.why == Why::Odd(Odd::ClockBack))
        )
    );
    assert!(stage.floor.deadline().is_none_or(|at| at > 5_000));
}
