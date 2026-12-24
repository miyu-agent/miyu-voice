//! 施工单 LV-3 第六节：压低和打断、「让它停」、「对它说」。

use crate::floor::stage::{Stage, judged, sentence, to_ai, written};
use crate::{Action, Event, Kind, Reason, State, To, What, Why};

/// AI 在回甲的话：三句各 2 秒排着。交回舞台和第一句开播的时间。
fn speaking(seed: u64) -> (Stage, u64) {
    let mut stage = Stage::new(seed).player();
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, to_ai("l1", 1_000));
    stage.at(1_150, sentence(1, 1, 2_000));
    stage.at(1_160, sentence(1, 2, 2_000));
    stage.at(1_170, sentence(1, 3, 2_000));
    stage.until(1_700);
    let first = stage.plays()[0].0;
    (stage, first)
}

/// 停下的次数：施工 LV-47 起人声打断时正在播的那一句是停下但留着（`Hold`），也算；施工 LV-62 起人开口时就停下的也是
/// `Hold`。
fn stops(stage: &Stage) -> usize {
    stage
        .find(|action| matches!(action, Action::Stop | Action::Hold { .. }))
        .len()
}

/// 施工 LV-62：原来只压低、恢复音量，第 1 句接着播完。现在开口就停下第 1 句（不压低），人声 300 毫秒就结束（短的一声），
/// 结束以后 300 毫秒从头重播第 1 句，接着照常播完；不留着、不打断。
#[test]
fn a_voice_that_ends_after_300_ms_holds_and_replays_the_sentence() {
    let (mut stage, first) = speaking(1);
    let onset = first + 500;
    stage.at(onset, Event::Onset { at: onset });
    stage.at(onset + 300, Event::Quiet { at: onset + 300 });
    stage.until(onset + 10_000);
    let around: Vec<Action> = stage
        .actions
        .iter()
        .filter(|(at, action)| {
            (onset..=onset + 300).contains(at) && !matches!(action, Action::Log(_))
        })
        .map(|(_, action)| action.clone())
        .collect();
    assert_eq!(around, [Action::Hold { id: 1 }]);
    assert_eq!(stops(&stage), 1);
    assert!(
        stage
            .find(|action| matches!(
                action,
                Action::Interrupt { .. } | Action::Park { .. } | Action::Duck
            ))
            .is_empty()
    );
    let plays = stage.plays();
    assert_eq!(plays[1], (onset + 600, 1), "人声结束以后 300 毫秒重播");
    let ids: Vec<u64> = plays.iter().map(|(_, id)| *id).collect();
    assert_eq!(ids, [1, 1, 2, 3], "重播以后照常播完");
}

/// 施工 LV-47：人声攒够 800 毫秒，这一轮留着（`Park`），不交「打断这一轮」；那句话一直没有判断：人声结束以后 3 秒接着说，
/// 第 2 句从头再播，接着第 3 句。施工 LV-62：正在播的第 2 句在开口时就停下但留着（`Hold`），原来是攒够 800 毫秒时才停。
#[test]
fn a_voice_that_lasts_800_ms_holds_the_sentence_and_parks_the_round() {
    let (mut stage, first) = speaking(1);
    stage.at(first + 100, Event::RoundEnded { round: 1 });
    // 第 2 句在 first + 2000 开播，播了 500 毫秒时有人开口：马上停下；800 毫秒（默认的 cut_after，2026-12-15 从 700 改的）时留着。
    let onset = first + 2_500;
    stage.at(onset, Event::Onset { at: onset });
    stage.until(onset + 799);
    assert_eq!(stops(&stage), 1, "开口就停");
    assert!(
        stage
            .find(|action| matches!(action, Action::Park { .. }))
            .is_empty(),
        "不到 800 毫秒不留着"
    );
    stage.until(onset + 800);
    assert_eq!(
        stage.find(|action| matches!(action, Action::Hold { .. } | Action::Park { .. })),
        [
            (onset, Action::Hold { id: 2 }),
            (onset + 800, Action::Park { round: 1 })
        ]
    );
    assert!(
        stage
            .find(|action| matches!(action, Action::Interrupt { .. } | Action::Stop))
            .is_empty()
    );
    assert_eq!(stage.floor.held().parked, 1);
    let quiet = onset + 3_000;
    stage.at(quiet, Event::Quiet { at: quiet });
    stage.until(quiet + 2_999);
    assert!(
        stage
            .find(|action| matches!(action, Action::Resume { .. }))
            .is_empty(),
        "3 秒以内等那句话的结果"
    );
    stage.until(quiet + 20_000);
    assert_eq!(
        stage.find(|action| matches!(action, Action::Resume { .. })),
        [(quiet + 3_000, Action::Resume { round: 1 })]
    );
    let ids: Vec<u64> = stage.plays().iter().map(|(_, id)| *id).collect();
    assert_eq!(ids, [1, 2, 2, 3], "第 2 句从头再播，接着第 3 句");
    assert!(stage.noted(What::Finish(1)));
    assert_eq!(stage.floor.state(), State::Quiet);
}

/// 剩下不到 500 毫秒的照旧让它播完（算播完了）、压低；人声攒够 800 毫秒时这一轮照样留着，接着说的是第 3 句。施工 LV-62：
/// 原来在第 2 句还剩 1100 毫秒时开口（攒够 800 毫秒那一刻剩 300 毫秒，记「让它播完」）；开口就停以后，剩下不到 500 毫秒
/// 要在开口时就不到，所以改成还剩 300 毫秒时开口，这一句在攒够以前就播完了，不再记「让它播完」。
#[test]
fn a_sentence_with_less_than_500_ms_left_is_let_finish() {
    let (mut stage, first) = speaking(1);
    // 第 2 句在 first + 2000 开播；first + 3700 开口，这一句只剩 300 毫秒。
    let onset = first + 3_700;
    stage.at(onset, Event::Onset { at: onset });
    assert_eq!(
        stage.find(|action| *action == Action::Duck),
        [(onset, Action::Duck)],
        "照旧压低"
    );
    stage.until(onset + 800);
    assert_eq!(stops(&stage), 0, "剩下不到 500 毫秒不停");
    assert!(stage.noted(What::Park(1)));
    stage.until(onset + 1_200);
    assert!(
        stage
            .events
            .iter()
            .any(|(at, event)| *event == Event::PlayEnded { id: 2 } && *at == first + 4_000),
        "第 2 句播完了"
    );
    stage.at(onset + 3_000, Event::Quiet { at: onset + 3_000 });
    stage.until(onset + 20_000);
    let ids: Vec<u64> = stage.plays().iter().map(|(_, id)| *id).collect();
    assert_eq!(ids, [1, 2, 3], "接着说第 3 句");
    assert!(
        stage
            .find(|action| matches!(action, Action::Interrupt { .. }))
            .is_empty()
    );
}

#[test]
fn while_preparing_a_voice_holds_the_sentences_and_more_than_8_seconds_expires_them() {
    // 判断到了、一轮开始了，甲又开口：句子留着，人声结束以后按间隔表播，不打断。
    let mut stage = Stage::new(5).player();
    stage.at(0, to_ai("l1", 0));
    stage.at(100, Event::Onset { at: 100 });
    stage.at(300, sentence(1, 1, 1_000));
    stage.at(2_000, Event::Quiet { at: 2_000 });
    stage.at(2_100, judged("l2", To::Other, 2_000));
    stage.until(10_000);
    assert!(
        stage
            .find(|action| matches!(action, Action::Interrupt { .. }))
            .is_empty()
    );
    let plays = stage.plays();
    assert_eq!(plays.len(), 1);
    assert!((2_200..=2_600).contains(&plays[0].0), "{plays:?}");
    // 另一次：人声持续超过 8 秒，准备好的句子过期，交「没说出来」。
    let mut stage = Stage::new(5).player();
    stage.at(0, to_ai("l1", 0));
    stage.at(100, Event::Onset { at: 100 });
    stage.at(300, sentence(1, 1, 1_000));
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
    assert!(
        stage
            .notes()
            .iter()
            .any(|(_, note)| note.why == Why::LongVoice)
    );
    stage.at(12_000, Event::Quiet { at: 12_000 });
    stage.until(20_000);
    assert!(stage.plays().is_empty());
}

#[test]
fn hush_stops_at_once_and_keeps_quiet_for_30_seconds_but_still_answers() {
    let (mut stage, first) = speaking(2);
    let hush = first + 500;
    stage.at(hush, Event::Hush);
    assert_eq!(stops(&stage), 1);
    assert_eq!(
        stage
            .find(|action| matches!(action, Action::Interrupt { .. }))
            .len(),
        1
    );
    // 30 秒内普通的文字不开始一轮；到了 30 秒才开始。
    stage.post(hush + 1_000, written("p1", Kind::Plain));
    stage.until(hush + 29_999);
    assert_eq!(stage.starts().len(), 1);
    // 对它说话照常回。
    let mut other = speaking(2).0;
    other.at(hush, Event::Hush);
    other.at(hush + 2_000, Event::Onset { at: hush + 2_000 });
    other.at(hush + 3_000, Event::Quiet { at: hush + 3_000 });
    other.at(hush + 3_100, to_ai("l2", hush + 3_000));
    let starts = other.starts();
    assert_eq!(starts.len(), 2);
    assert_eq!(starts[1].1.reason, Reason::Addressed);
    assert_eq!(starts[1].0, hush + 3_100);
    stage.until(hush + 30_000);
    let starts = stage.starts();
    assert_eq!(starts.len(), 2);
    assert_eq!(
        (starts[1].0, starts[1].1.reason),
        (hush + 30_000, Reason::Plain)
    );
}

#[test]
fn turning_address_on_while_the_ai_speaks_stops_it_and_turning_it_off_mid_speech_ends_the_line() {
    let (mut stage, first) = speaking(3);
    stage.at(first + 100, Event::Address { on: true });
    assert_eq!(stops(&stage), 1);
    assert_eq!(
        stage
            .find(|action| matches!(action, Action::Interrupt { .. }))
            .len(),
        1
    );
    // 人说到一半关掉：交「就地结束这一句」；没人说话时关掉什么都不交。
    stage.at(first + 1_000, Event::Onset { at: first + 1_000 });
    stage.at(first + 1_500, Event::Address { on: false });
    assert_eq!(
        stage.find(|action| *action == Action::EndUtterance),
        [(first + 1_500, Action::EndUtterance)]
    );
    stage.at(first + 2_000, Event::Quiet { at: first + 2_000 });
    stage.at(first + 2_500, Event::Address { on: false });
    assert_eq!(
        stage.find(|action| *action == Action::EndUtterance).len(),
        1
    );
    // 「对它说」打开时 AI 没在说：不停。
    let mut quiet = Stage::new(3);
    quiet.at(0, Event::Address { on: true });
    assert!(quiet.actions.is_empty());
}

mod cancel;
mod hush;
mod pause;
