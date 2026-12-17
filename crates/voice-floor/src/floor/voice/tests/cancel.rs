//! 施工 LV-19：后端一直不说话，调用者交「收住这一轮」（[`Event::Cancel`]）。走打断的路，但不算「它选择不说」（不翻倍）、
//! 不设「让它停」之后的那段时间、欠的致谢不补；回过的行不再回。

use crate::floor::stage::{Stage, paid, sentence, written};
use crate::{Action, Event, Kind, Odd, Previous, Reason, State, What, Why};

/// 一条普通的文字在 0 开了第 1 轮，后端开始了、开始用工具。
fn working() -> Stage {
    let mut stage = Stage::new(7).player();
    stage.post(0, written("T1", Kind::Plain));
    stage.at(50, Event::RoundStarted { round: 1 });
    stage.at(100, Event::ToolStarted { round: 1 });
    stage
}

#[test]
fn a_cancelled_round_is_interrupted_but_not_silent() {
    let mut stage = working();
    stage.at(2_000, Event::Cancel { round: 1 });
    assert_eq!(
        stage
            .find(|action| matches!(action, Action::Interrupt { round: 1, .. }))
            .len(),
        1
    );
    assert!(
        stage
            .notes()
            .iter()
            .any(|(_, note)| note.what == What::Interrupt(1) && note.why == Why::Cancel)
    );
    assert!(
        !stage
            .notes()
            .iter()
            .any(|(_, note)| matches!(note.what, What::Double(..)))
    );
    assert_eq!(stage.floor.state(), State::Quiet);
    // 回过的那一条不再回；下一条普通文字照平常的规则开始，开始时「上一轮」是「被收住了」。施工 LV-36 起普通的文字只看离 AI
    // 上次说完多久（原来还看离这一种上一轮结束 4 秒，那时是 6000）：AI 还没出过声，来了就开始。
    stage.post(3_000, written("T2", Kind::Plain));
    stage.until(20_000);
    let starts = stage.starts();
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(starts[1].0, 3_000);
    assert_eq!(starts[1].1.lines, ["T2"]);
    assert_eq!(starts[1].1.situation.previous, Previous::Cancelled);
}

/// 对照：同样的一轮正常结束、一句都没出，是「它选择不说」（上一轮是 `Silent`）。原来普通的文字下一条要等翻了倍的 8 秒
/// （第 10000 毫秒）；施工 LV-36 起普通的文字不翻倍，下一条来了就开始，也不记翻倍。
#[test]
fn the_same_round_ended_silently_is_silent_but_a_plain_text_no_longer_doubles() {
    let mut stage = working();
    stage.at(1_000, Event::ToolReturned { round: 1 });
    stage.at(2_000, Event::RoundEnded { round: 1 });
    stage.post(3_000, written("T2", Kind::Plain));
    stage.until(20_000);
    assert_eq!(stage.starts()[1].0, 3_000);
    assert_eq!(stage.starts()[1].1.situation.previous, Previous::Silent);
    assert!(
        !stage
            .notes()
            .iter()
            .any(|(_, note)| matches!(note.what, What::Double(..)))
    );
}

#[test]
fn a_cancelled_paid_round_is_not_followed_up() {
    let mut stage = Stage::new(7).player();
    stage.post(0, paid("P1", &["样本观众"]));
    stage.at(50, Event::RoundStarted { round: 1 });
    stage.at(100, Event::ToolStarted { round: 1 });
    stage.at(2_000, Event::Cancel { round: 1 });
    stage.until(60_000);
    // 之后只有安静了很久的那一轮（40 秒），不回 P1、不补谢。
    let later: Vec<(Reason, Vec<String>)> = stage.starts()[1..]
        .iter()
        .map(|(_, start)| (start.reason, start.lines.clone()))
        .collect();
    assert_eq!(later, [(Reason::Silence, Vec::new())]);
    assert!(
        !stage
            .notes()
            .iter()
            .any(|(_, note)| matches!(note.what, What::Owe(_)))
    );
    assert_ne!(stage.starts()[0].1.reason, Reason::Thanks);
}

#[test]
fn cancelling_another_round_is_only_noted() {
    let mut stage = working();
    stage.at(2_000, Event::Cancel { round: 9 });
    assert!(
        stage
            .find(|action| matches!(action, Action::Interrupt { .. }))
            .is_empty()
    );
    assert!(
        stage
            .notes()
            .iter()
            .any(|(_, note)| note.what == What::Ignore && note.why == Why::Odd(Odd::NotThisRound))
    );
    assert_eq!(stage.floor.state(), State::Working);
}

/// 收住时还在播这一轮先前的一句：照打断停下，交出听到了哪里。
#[test]
fn a_sentence_still_playing_is_stopped() {
    let mut stage = Stage::new(7).player();
    stage.post(0, written("T1", Kind::Plain));
    stage.at(50, Event::RoundStarted { round: 1 });
    stage.at(60, sentence(1, 1, 5_000));
    stage.until(1_000);
    assert_eq!(stage.plays().len(), 1);
    stage.at(1_000, Event::ToolStarted { round: 1 });
    stage.at(2_000, Event::Cancel { round: 1 });
    assert_eq!(stage.find(|action| matches!(action, Action::Stop)).len(), 1);
    let reached = stage.find(|action| matches!(action, Action::Interrupt { .. }));
    let Some((_, Action::Interrupt { reached, .. })) = reached.first() else {
        panic!("no interrupt: {reached:?}");
    };
    assert_eq!(reached.cut.map(|(id, _)| id), Some(1));
}
