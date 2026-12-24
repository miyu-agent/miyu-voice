//! 施工 LV-76：被打断以后，听完人说了什么再决定接着说什么。

use crate::floor::stage::{Stage, judged, paid, ready, sentence, to_ai, written};
use crate::{Action, Event, FloorConfig, Kind, Reached, Reason, To, What, Why};

/// 一条文字的一轮：三句各 2 秒，后端说完了。交回舞台和第一句开播的时间。
fn speaking(seed: u64, event: Event) -> (Stage, u64) {
    let config = FloorConfig {
        plain_after: 0,
        give_way: 0,
        ..FloorConfig::default()
    };
    let mut stage = Stage::with(config, seed).player();
    stage.post(0, event);
    say(&mut stage, 10, 1, 1);
    let first = stage.plays()[0].0;
    (stage, first)
}

fn plain(seed: u64) -> (Stage, u64) {
    speaking(seed, written("t1", Kind::Plain))
}

/// 后端在 `at` 交出 `round` 这一轮的三句（编号从 `id` 起），说完了。
fn say(stage: &mut Stage, at: u64, round: u64, id: u64) {
    for index in 0..3 {
        stage.at(at + index, sentence(round, id + index, 2_000));
    }
    stage.at(at + 10, Event::RoundEnded { round });
}

/// 在 `onset` 开口，说 `length` 毫秒；交回人声结束的时刻。
fn voice(stage: &mut Stage, onset: u64, length: u64) -> u64 {
    stage.at(onset, Event::Onset { at: onset });
    stage.until(onset + length.min(800));
    let quiet = onset + length;
    stage.at(quiet, Event::Quiet { at: quiet });
    quiet
}

fn ids(stage: &Stage) -> Vec<u64> {
    stage.plays().iter().map(|(_, id)| *id).collect()
}

fn resumed(stage: &Stage) -> bool {
    !stage
        .find(|action| matches!(action, Action::Resume { .. }))
        .is_empty()
}

fn interrupts(stage: &Stage) -> Vec<(u64, Action)> {
    stage.find(|action| matches!(action, Action::Interrupt { .. }))
}

/// 头一轮以后开的轮：时刻、原因、回的行、被打断的是哪一轮。
fn later(stage: &Stage) -> Vec<(u64, Reason, Vec<String>, Option<u64>)> {
    stage
        .starts()
        .into_iter()
        .skip(1)
        .map(|(at, start)| (at, start.reason, start.lines, start.cut))
        .collect()
}

fn lines(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|line| (*line).to_string()).collect()
}

/// 有字、不是对 AI 说的三种（不确定、念弹幕、对别人说的）：判断一到，旧的一轮作废（听到了哪里含停下的那一句播了多久），人声静够
/// 以后开一轮「被打断以后」，回的是打断它的那一行；不接着说旧的，也不为同一句另开「不确定」。
#[test]
fn words_that_are_not_for_the_ai_open_one_more_round_after_the_usual_settle() {
    let post = To::Post {
        id: "t9".to_string(),
        from: "观众".to_string(),
    };
    for (seed, to) in [(1, To::Unsure), (2, To::Other), (3, post)] {
        let (mut stage, first) = plain(seed);
        let quiet = voice(&mut stage, first + 2_500, 2_000);
        stage.at(quiet + 300, judged("l1", to, quiet));
        let reached = Reached {
            done: vec![1],
            cut: Some((2, 500)),
        };
        assert_eq!(
            interrupts(&stage),
            [(quiet + 300, Action::Interrupt { round: 1, reached })]
        );
        stage.until(quiet + 1_499);
        assert_eq!(stage.starts().len(), 1, "人声还没静够");
        stage.at(quiet + 1_500, Event::Tick);
        assert_eq!(
            later(&stage),
            [(quiet + 1_500, Reason::CutOff, lines(&["l1"]), Some(1))]
        );
        say(&mut stage, quiet + 2_000, 2, 11);
        stage.until(quiet + 30_000);
        assert!(!resumed(&stage));
        assert_eq!(ids(&stage), [1, 2, 11, 12, 13], "旧的第 2 句不再从头说");
        assert_eq!(stage.starts().len(), 2);
        assert!(!stage.floor.unspoken());
    }
}

/// 判成对 AI 说的：旧的一轮作废，只为那句话开一轮；之后不接着说旧的，也没有「被打断以后」的一轮。
#[test]
fn a_line_to_the_ai_is_answered_and_the_old_round_is_never_resumed() {
    let (mut stage, first) = plain(4);
    let quiet = voice(&mut stage, first + 2_500, 2_000);
    stage.at(quiet + 300, to_ai("l1", quiet));
    assert_eq!(interrupts(&stage).len(), 1);
    assert_eq!(
        later(&stage),
        [(quiet + 300, Reason::Addressed, lines(&["l1"]), None)]
    );
    say(&mut stage, quiet + 400, 2, 11);
    stage.until(quiet + 35_000);
    assert!(!resumed(&stage));
    assert_eq!(ids(&stage), [1, 2, 11, 12, 13]);
    assert_eq!(stage.starts().len(), 2);
}

/// 没有字（一直没有判断）：等满 3 秒，照旧从停下的那一句接着说。
#[test]
fn a_voice_without_words_still_lets_it_go_on() {
    let (mut stage, first) = plain(5);
    let quiet = voice(&mut stage, first + 2_500, 2_000);
    stage.until(quiet + 12_000);
    assert_eq!(
        stage.find(|action| matches!(action, Action::Resume { .. })),
        [(quiet + 3_000, Action::Resume { round: 1 })]
    );
    assert!(interrupts(&stage).is_empty());
    assert_eq!(ids(&stage), [1, 2, 2, 3]);
}

/// 认得慢：等满 3 秒已经接着说了，那句话的字才认出来：停下、作废，照样分是不是对 AI 说的。之后短短应的一声不算那句话。
#[test]
fn words_recognized_too_late_stop_the_old_round_again() {
    for (seed, to, reason) in [
        (21, To::Ai, Reason::Addressed),
        (22, To::Unsure, Reason::CutOff),
    ] {
        let (mut stage, first) = plain(seed);
        let quiet = voice(&mut stage, first + 2_500, 2_000);
        let late = quiet + 3_600;
        stage.at(late, judged("l1", to, quiet));
        let reached = Reached {
            done: vec![1],
            cut: Some((2, 600)),
        };
        assert_eq!(
            interrupts(&stage),
            [(late, Action::Interrupt { round: 1, reached })]
        );
        assert_eq!(
            stage.find(|action| matches!(action, Action::Stop)),
            [(late, Action::Stop)]
        );
        stage.until(quiet + 30_000);
        let rounds = later(&stage);
        assert_eq!(rounds.len(), 1);
        assert_eq!((rounds[0].0, rounds[0].1), (late, reason));
        assert_eq!(ids(&stage), [1, 2, 2]);
    }

    let (mut stage, first) = plain(23);
    let quiet = voice(&mut stage, first + 2_500, 2_000);
    let blip = quiet + 3_500;
    voice(&mut stage, blip, 300);
    stage.at(blip + 600, judged("l1", To::Other, blip + 300));
    stage.until(quiet + 20_000);
    assert!(interrupts(&stage).is_empty());
    assert!(stage.noted(What::Finish(1)));
}

/// 一次人声切成几段认：头一段有字就作废，后面几段一起算进回的行，等最后一段的结果；后面有一段是对 AI 说的，只为它开一轮。
#[test]
fn every_piece_of_the_interruption_is_answered_together() {
    let run = |seed: u64, last: To| {
        let (mut stage, first) = plain(seed);
        let onset = first + 2_500;
        stage.at(onset, Event::Onset { at: onset });
        stage.at(onset + 2_000, judged("l1", To::Unsure, onset + 1_500));
        assert_eq!(interrupts(&stage).len(), 1, "头一段有字就作废");
        let quiet = onset + 4_000;
        stage.at(quiet, Event::Quiet { at: quiet });
        stage.at(quiet + 2_500, judged("l2", last, quiet));
        stage.until(quiet + 4_000);
        (later(&stage), quiet)
    };
    let (rounds, quiet) = run(6, To::Other);
    assert_eq!(
        rounds,
        [(quiet + 2_500, Reason::CutOff, lines(&["l1", "l2"]), Some(1))],
        "静够了也等最后一段认出来"
    );
    let (rounds, quiet) = run(7, To::Ai);
    assert_eq!(
        rounds,
        [(quiet + 2_500, Reason::Addressed, lines(&["l2"]), None)]
    );
}

/// 人声攒够 800 毫秒以前，前面的半句已经认出来了：一留着就作废。
#[test]
fn words_recognized_before_the_round_is_parked_count_too() {
    let (mut stage, first) = plain(8);
    let onset = first + 2_500;
    stage.at(onset, Event::Onset { at: onset });
    stage.at(onset + 400, Event::Pause { at: onset + 400 });
    stage.at(onset + 1_000, judged("l1", To::Unsure, onset + 400));
    assert!(interrupts(&stage).is_empty(), "还没攒够");
    stage.at(onset + 1_100, Event::Resume { at: onset + 1_100 });
    stage.until(onset + 1_500);
    assert!(stage.noted(What::Park(1)));
    assert_eq!(interrupts(&stage).len(), 1);
    // 同一次人声后面没认出字：照头一段的算。
    let quiet = onset + 2_000;
    stage.at(quiet, Event::Quiet { at: quiet });
    stage.until(quiet + 10_000);
    assert_eq!(
        later(&stage),
        [(quiet + 3_000, Reason::CutOff, lines(&["l1"]), Some(1))]
    );
}

/// 并进了正在说的那一轮的话，之后同一次人声打断了它、后面又没有认出字：不算结果，照旧接着说（作废了那句话就没有人回）。
#[test]
fn a_line_merged_into_the_round_does_not_void_it() {
    let mut stage = Stage::new(9).player();
    let quiet = voice(&mut stage, 0, 1_000);
    stage.at(quiet + 100, to_ai("l1", quiet));
    stage.at(quiet + 200, sentence(1, 1, 4_000));
    stage.until(quiet + 700);
    let onset = stage.plays()[0].0 + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    stage.at(onset + 300, Event::Pause { at: onset + 300 });
    stage.at(onset + 900, to_ai("l2", onset + 300));
    assert!(stage.noted(What::Merge(1)));
    stage.at(onset + 1_000, Event::Resume { at: onset + 1_000 });
    let quiet = onset + 2_000;
    stage.at(quiet, Event::Quiet { at: quiet });
    assert!(stage.noted(What::Park(1)));
    stage.until(quiet + 3_000);
    assert!(interrupts(&stage).is_empty());
    assert!(resumed(&stage));
}

/// 快播完的那一句让它播完、后面没有了：不算被打断，就地收尾，不再开一轮。
#[test]
fn a_round_with_only_its_last_words_left_is_not_cut_off() {
    let mut stage = Stage::new(10).player();
    stage.post(0, written("t1", Kind::Plain));
    stage.at(10, sentence(1, 1, 2_000));
    stage.at(20, Event::RoundEnded { round: 1 });
    let first = stage.plays()[0].0;
    // 短的一声停过一次，重播时只压低：攒够 800 毫秒时还剩 200 毫秒。
    voice(&mut stage, first + 300, 200);
    stage.until(first + 800);
    let onset = first + 1_800;
    stage.at(onset, Event::Onset { at: onset });
    stage.until(onset + 800);
    assert!(stage.noted(What::LetFinish(1)));
    stage.at(onset + 850, judged("l1", To::Other, onset + 700));
    stage.at(onset + 1_500, Event::Quiet { at: onset + 1_500 });
    stage.until(onset + 20_000);
    assert!(interrupts(&stage).is_empty());
    assert!(stage.noted(What::Finish(1)));
    assert_eq!(stage.starts().len(), 1);
}

/// 「让它停」、打开「对它说」、换会话：等着开的那一轮不开了。「让它停」以后 30 秒里被打断的（人叫它名字开的一轮）也不开。
#[test]
fn hush_address_and_switch_take_the_next_round_away() {
    let switch = Event::Switch {
        plain_after: None,
        speak_max: None,
    };
    for (seed, event) in [
        (11, Event::Hush),
        (12, Event::Address { on: true }),
        (13, switch),
    ] {
        let (mut stage, first) = plain(seed);
        let quiet = voice(&mut stage, first + 2_500, 2_000);
        stage.at(quiet + 300, judged("l1", To::Other, quiet));
        assert_eq!(stage.floor.held().cutoff, 1);
        assert!(stage.floor.unspoken());
        stage.at(quiet + 400, event);
        assert_eq!(stage.floor.held().cutoff, 0);
        stage.until(quiet + 30_000);
        assert_eq!(stage.starts().len(), 1);
        assert_eq!(ids(&stage), [1, 2]);
    }
    let mut stage = Stage::new(14).player();
    stage.at(0, Event::Hush);
    let quiet = voice(&mut stage, 1_000, 1_000);
    stage.at(quiet + 100, to_ai("l1", quiet));
    say(&mut stage, quiet + 200, 1, 1);
    stage.until(quiet + 700);
    let onset = stage.plays()[0].0 + 1_000;
    let quiet = voice(&mut stage, onset, 1_500);
    stage.at(quiet + 300, judged("l2", To::Other, quiet));
    assert_eq!(interrupts(&stage).len(), 1, "旧的照样作废");
    stage.until(30_000);
    assert_eq!(stage.starts().len(), 1);
    assert!(
        stage
            .notes()
            .iter()
            .any(|(_, note)| (note.what, note.why) == (What::CutOff(1), Why::Late))
    );
}

/// 人一直在说，从被打断算起过了 20 秒：不开了，旧的也不再说。
#[test]
fn after_20_seconds_the_moment_has_passed() {
    let (mut stage, first) = speaking(15, written("n1", Kind::Named));
    let onset = first + 2_500;
    stage.at(onset, Event::Onset { at: onset });
    stage.at(onset + 3_000, judged("l1", To::Other, onset + 2_000));
    let quiet = onset + 19_500;
    stage.at(quiet, Event::Quiet { at: quiet });
    stage.at(quiet + 300, judged("l2", To::Other, quiet));
    assert_eq!(stage.floor.held().cutoff, 1);
    stage.until(onset + 20_800);
    assert_eq!(stage.floor.held().cutoff, 0, "留着是在开口以后 800 毫秒");
    stage.until(quiet + 20_000);
    assert_eq!(stage.starts().len(), 1);
    assert_eq!(ids(&stage), [1, 2]);
}

/// 再开的一轮自己又被打断：照同样的规矩再来，连着最多 2 次，第 3 次作废了不再开。
#[test]
fn it_is_cut_off_at_most_twice_in_a_row() {
    let (mut stage, first) = plain(16);
    let mut onset = first + 2_500;
    for round in 2..=4_u64 {
        let quiet = voice(&mut stage, onset, 1_000);
        let line = format!("l{round}");
        stage.at(quiet + 300, judged(&line, To::Other, quiet));
        stage.until(quiet + 1_500);
        if round == 4 {
            break;
        }
        assert_eq!(
            later(&stage).last(),
            Some(&(quiet + 1_500, Reason::CutOff, vec![line], Some(round - 1)))
        );
        say(&mut stage, quiet + 1_600, round, round * 10);
        stage.until(quiet + 3_000);
        let play = stage.plays().last().unwrap().0;
        onset = play + 1_000;
    }
    assert_eq!(interrupts(&stage).len(), 3);
    stage.until(onset + 30_000);
    assert_eq!(stage.starts().len(), 3);
    assert!(!resumed(&stage));
}

/// 排在旧的那一轮原来的位置：没念到名字的先补上名字，再是它，最后才请宿主写后来的付费的。它选择不说，不算「不确定」的翻倍。
#[test]
fn it_takes_the_place_of_the_round_that_was_cut_off() {
    let (mut stage, first) = speaking(17, paid("p1", &["阿青"]));
    let quiet = voice(&mut stage, first + 2_500, 2_000);
    stage.at(quiet + 100, paid("p2", &[]));
    stage.at(quiet + 300, judged("l1", To::Unsure, quiet));
    let invited = |stage: &Stage| {
        stage
            .find(|action| matches!(action, Action::Invite { ids } if ids == &["p2"]))
            .len()
    };
    stage.until(quiet + 1_500);
    assert_eq!(later(&stage)[0].1, Reason::Thanks);
    say(&mut stage, quiet + 1_600, 2, 11);
    stage.until(quiet + 12_000);
    let rounds = later(&stage);
    assert_eq!(
        (rounds[1].1, &rounds[1].2, rounds[1].3),
        (Reason::CutOff, &lines(&["l1"]), Some(1))
    );
    assert_eq!(invited(&stage), 0, "它还没说完");
    stage.at(quiet + 12_100, Event::RoundEnded { round: 3 });
    assert_eq!(invited(&stage), 1);
    assert!(
        !stage
            .notes()
            .iter()
            .any(|(_, note)| matches!(note.what, What::Double(..)))
    );
}

/// 被打断的是人对 AI 说话的那一轮、说的话又不是对它说的：同样作废、再开一轮，排在所有文字前面。
#[test]
fn a_reply_to_a_person_is_cut_off_the_same_way() {
    let mut stage = Stage::new(18).player();
    let quiet = voice(&mut stage, 0, 1_000);
    stage.at(quiet + 100, to_ai("l1", quiet));
    say(&mut stage, quiet + 200, 1, 1);
    stage.until(quiet + 700);
    let onset = stage.plays()[0].0 + 1_000;
    let quiet = voice(&mut stage, onset, 1_500);
    stage.post(quiet + 100, written("n1", Kind::Named));
    stage.at(quiet + 300, judged("l2", To::Unsure, quiet));
    stage.until(quiet + 1_500);
    assert_eq!(
        later(&stage),
        [(quiet + 1_500, Reason::CutOff, lines(&["l2"]), Some(1))]
    );
    stage.at(quiet + 1_600, Event::RoundEnded { round: 2 });
    stage.until(quiet + 12_000);
    assert_eq!(later(&stage)[1].1, Reason::Named);
}

/// 刚要播第一句、还没出声就有人开口：一个字都没人听到，不算说到一半。普通的收回，等人说完重新写；点名的留着，等轮到了从头说，
/// 过了 20 秒也不作废。
#[test]
fn a_round_that_had_not_made_a_sound_is_not_cut_off() {
    let run = |seed: u64, kind: Kind| {
        // 播放那一头由测试报。
        let mut stage = Stage::new(seed);
        stage.at(0, written("t1", kind));
        stage.at(10, ready("t1"));
        stage.at(20, sentence(1, 1, 2_000));
        stage.at(30, Event::RoundEnded { round: 1 });
        assert_eq!(stage.plays(), [(20, 1)]);
        let onset = 40;
        stage.at(onset, Event::Onset { at: onset });
        stage.until(onset + 800);
        let quiet = onset + 22_000;
        stage.at(onset + 5_000, judged("l1", To::Other, onset + 4_000));
        stage.at(quiet, Event::Quiet { at: quiet });
        stage.at(quiet + 100, judged("l2", To::Other, quiet));
        stage.until(quiet + 1_500);
        stage
    };
    let stage = run(19, Kind::Plain);
    assert!(
        !stage
            .find(|action| matches!(action, Action::Recall { round: Some(1), .. }))
            .is_empty()
    );
    let asked = stage.find(|action| matches!(action, Action::Invite { .. }));
    assert_eq!(asked.len(), 2);
    assert!(later(&stage).is_empty());

    let stage = run(20, Kind::Named);
    assert!(interrupts(&stage).is_empty());
    assert!(later(&stage).is_empty());
    assert!(resumed(&stage));
    assert_eq!(ids(&stage), [1, 1]);
}
