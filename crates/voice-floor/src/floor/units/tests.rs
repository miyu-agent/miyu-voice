//! 施工 LV-36：一个单位一轮、照交来的先后、队头没好就等、撤掉、后续、让出场、文字单位的轮不丢句子也不并进、「让它停」清队。

use crate::floor::stage::{Stage, follow, paid, ready, sentence, to_ai, withdraw, written};
use crate::{Action, Event, Kind, Odd, Reason, What, Why};

fn starts(stage: &Stage) -> Vec<(u64, Reason, Vec<String>)> {
    stage
        .starts()
        .into_iter()
        .map(|(at, start)| (at, start.reason, start.lines))
        .collect()
}

fn lines(stage: &Stage) -> Vec<String> {
    stage
        .starts()
        .into_iter()
        .flat_map(|(_, start)| start.lines)
        .collect()
}

fn unsaid(stage: &Stage) -> usize {
    stage
        .find(|action| matches!(action, Action::Unsaid { .. }))
        .len()
}

fn noted_odd(stage: &Stage, odd: Odd) -> bool {
    stage
        .notes()
        .iter()
        .any(|(_, note)| note.what == What::Ignore && note.why == Why::Odd(odd))
}

/// 把普通文字要离 AI 说完多久交成 0（场景以后都这样交，设计第九节第 12 条）。
fn no_plain_after(stage: &mut Stage) {
    stage.at(
        0,
        Event::Switch {
            plain_after: Some(0),
            speak_max: None,
        },
    );
}

#[test]
fn every_unit_gets_one_round_in_the_order_it_came() {
    let mut stage = Stage::new(1).player().backend(200, 1_000, 2);
    no_plain_after(&mut stage);
    stage.post(10, written("t1", Kind::Plain));
    stage.post(20, written("t2", Kind::Named));
    stage.post(30, written("t3", Kind::Plain));
    // 安静了很久的那一轮（40 秒）以前。
    stage.until(30_000);
    let got = starts(&stage);
    assert_eq!(
        got.iter()
            .map(|(_, reason, lines)| (*reason, lines.clone()))
            .collect::<Vec<_>>(),
        [
            (Reason::Plain, vec!["t1".to_string()]),
            (Reason::Named, vec!["t2".to_string()]),
            (Reason::Plain, vec!["t3".to_string()]),
        ]
    );
    // 两个单位之间照间隔表停（另一轮的第一句：1000 到 2500 毫秒），没有零间隔。
    let plays = stage.plays();
    assert_eq!(plays.len(), 6);
    for pair in [(1, 2), (3, 4)] {
        let gap = plays[pair.1].0 - (plays[pair.0].0 + 1_000);
        assert!((1_000..=2_500).contains(&gap), "{gap}");
    }
}

#[test]
fn a_later_unit_that_is_ready_first_waits_for_the_head() {
    let mut stage = Stage::new(2).player().backend(200, 1_000, 1);
    stage.at(0, written("a", Kind::Named));
    stage.post(100, written("b", Kind::Named));
    stage.until(10_000);
    assert!(stage.starts().is_empty(), "队头没好：不越过它开后面的");
    stage.at(10_000, ready("a"));
    stage.until(60_000);
    assert_eq!(lines(&stage), ["a", "b"]);
    assert_eq!(stage.starts()[0].0, 10_000);
}

#[test]
fn paid_goes_before_texts_when_both_are_ready_even_if_it_came_later() {
    let mut stage = Stage::new(3).player().backend(200, 1_000, 1);
    // 主人的一轮占着场，两个单位都在等。
    stage.at(0, to_ai("l1", 0));
    stage.post(100, written("t1", Kind::Named));
    stage.post(200, paid("m1", &[]));
    stage.post(300, written("t2", Kind::Named));
    stage.until(60_000);
    assert_eq!(lines(&stage), ["l1", "m1", "t1", "t2"]);
}

/// 施工 LV-70：一次只写一条，付费的在写的时候点名的等着、不请（原来各写各的，付费的没好时点名的先开）。
#[test]
fn a_paid_text_being_written_holds_back_the_texts() {
    let mut stage = Stage::new(4).player().backend(200, 1_000, 1);
    stage.at(0, paid("m1", &["阿青"]));
    stage.post(100, written("t1", Kind::Named));
    stage.until(5_000);
    assert!(stage.starts().is_empty());
    assert_eq!(
        stage.find(|action| matches!(action, Action::Invite { .. })),
        [(
            0,
            Action::Invite {
                ids: vec!["m1".to_string()]
            }
        )]
    );
    stage.at(5_000, ready("m1"));
    stage.until(60_000);
    let texts: Vec<String> = stage
        .starts()
        .into_iter()
        .filter(|(_, start)| start.reason != Reason::Thanks)
        .flat_map(|(_, start)| start.lines)
        .collect();
    assert_eq!(texts, ["m1", "t1"]);
}

#[test]
fn withdrawing_the_head_lets_the_next_start_at_once() {
    let mut stage = Stage::new(5).player().backend(200, 1_000, 1);
    stage.at(0, written("a", Kind::Named));
    stage.post(100, written("b", Kind::Named));
    stage.until(5_000);
    assert!(stage.starts().is_empty());
    stage.at(5_000, withdraw("a"));
    assert_eq!(
        starts(&stage),
        [(5_000, Reason::Named, vec!["b".to_string()])]
    );
    assert_eq!(stage.floor.held().texts, 0);
}

#[test]
fn unknown_and_repeated_ids_are_only_noted() {
    let mut stage = Stage::new(6);
    stage.at(0, ready("x"));
    assert!(noted_odd(&stage, Odd::NoUnit));
    let mut stage = Stage::new(6);
    stage.at(0, withdraw("x"));
    assert!(noted_odd(&stage, Odd::NoUnit));
    let mut stage = Stage::new(6);
    stage.at(0, Event::Onset { at: 0 });
    stage.at(10, written("a", Kind::Plain));
    stage.at(20, written("a", Kind::Named));
    assert!(noted_odd(&stage, Odd::SameUnit));
    assert_eq!(stage.floor.held().waiting, 1, "施工 LV-70：没请以前等着");
    // 已经开了轮的单位不在队里：撤它只记一笔，那一轮照跑。
    let mut stage = Stage::new(6).player();
    stage.post(0, written("a", Kind::Named));
    stage.at(100, withdraw("a"));
    assert!(noted_odd(&stage, Odd::NoUnit));
    assert!(
        stage
            .find(|action| matches!(action, Action::Interrupt { .. }))
            .is_empty()
    );
}

#[test]
fn a_follow_up_goes_to_the_back_of_its_line() {
    // 施工 LV-70：a 说完了才请 b（原来 b 一到就排在队里），所以后续在请了 b 以后来。
    let mut stage = Stage::new(7).player().backend(200, 1_000, 1);
    stage.post(0, written("a", Kind::Named));
    stage.at(100, written("b", Kind::Named));
    stage.until(1_200);
    stage.at(1_300, follow("a+1", Kind::Named));
    stage.at(1_300, ready("a+1"));
    stage.until(5_000);
    assert_eq!(lines(&stage), ["a"], "请了的 b 先说，后续等它");
    stage.at(5_000, ready("b"));
    stage.until(60_000);
    assert_eq!(lines(&stage), ["a", "b", "a+1"]);
}

#[test]
fn a_paid_follow_up_is_not_checked_for_thanks_and_does_not_count_as_text() {
    let mut stage = Stage::new(8)
        .player()
        .backend(200, 1_000, 1)
        .texts(&["好的", "嗯"]);
    stage.at(
        1_000,
        follow(
            "m1+1",
            Kind::Paid {
                words: vec!["阿青".to_string()],
            },
        ),
    );
    stage.at(1_000, ready("m1+1"));
    stage.until(30_000);
    let got = starts(&stage);
    assert_eq!(got[0], (1_000, Reason::Paid, vec!["m1+1".to_string()]));
    assert!(got.iter().all(|(_, reason, _)| *reason != Reason::Thanks));
    assert!(!stage.noted(What::Owe(1)));
    // 后续不算一条文字：「安静了很久」不从它来的时刻算。对照：同一时刻来一条文字（也没报好），从文字来的时刻算。
    let silence = |event: Event| {
        let mut stage = Stage::new(8);
        stage.at(0, Event::Mode(crate::Mode::Active));
        stage.at(10_000, event);
        // 宿主没写出来，撤掉（施工 LV-70：请了还没说的时候安静了很久不开）。
        stage.at(10_000, withdraw("x"));
        stage.until(100_000);
        starts(&stage)
            .iter()
            .find(|(_, reason, _)| *reason == Reason::Silence)
            .map(|(at, _, _)| *at)
    };
    assert_eq!(silence(follow("x+1", Kind::Named)), Some(40_000));
    assert_eq!(silence(written("x", Kind::Named)), Some(50_000));
}

#[test]
fn a_round_the_host_ends_early_plays_what_it_has_and_the_next_unit_follows() {
    let mut stage = Stage::new(9).player();
    no_plain_after(&mut stage);
    stage.post(10, written("t1", Kind::Plain));
    stage.at(100, Event::RoundStarted { round: 1 });
    stage.at(110, sentence(1, 1, 1_000));
    stage.at(120, sentence(1, 2, 1_000));
    // 宿主让它让出场（它开始调工具了）：用「后端说结束了」。
    stage.at(200, Event::RoundEnded { round: 1 });
    stage.post(300, written("t2", Kind::Plain));
    stage.until(2_200);
    let second = stage.starts();
    assert_eq!(second.len(), 2, "{second:?}");
    // 手里的两句播完（110 到 2110）就收尾，马上开下一个单位。
    assert_eq!(
        (second[1].0, second[1].1.lines.clone()),
        (2_110, vec!["t2".to_string()])
    );
    // 让出场以后迟到的这一轮的句子不播，交「没说出来」。
    stage.at(2_150, sentence(1, 3, 1_000));
    assert_eq!(unsaid(&stage), 1);
    // 下一个单位的第一句照间隔表停 1000 到 2500 毫秒。
    stage.at(2_200, sentence(2, 4, 1_000));
    stage.until(10_000);
    let play = stage
        .plays()
        .into_iter()
        .find(|(_, id)| *id == 4)
        .expect("the next unit plays");
    assert!((3_110..=4_610).contains(&play.0), "{}", play.0);
}

#[test]
fn a_text_round_keeps_its_sentences_through_a_long_voice_and_a_long_wait() {
    let run = |addressed: bool| {
        let mut stage = Stage::new(10).player();
        if addressed {
            stage.at(0, to_ai("l1", 0));
        } else {
            stage.post(0, written("t1", Kind::Named));
        }
        stage.at(50, Event::Onset { at: 50 });
        stage.at(100, sentence(1, 1, 1_000));
        stage.at(110, Event::RoundEnded { round: 1 });
        stage.at(20_000, Event::Quiet { at: 20_000 });
        stage.until(40_000);
        stage
    };
    let stage = run(false);
    assert_eq!(
        unsaid(&stage),
        0,
        "文字单位的轮：人声 20 秒、等了 20 秒也不丢"
    );
    let plays = stage.plays();
    assert_eq!(plays.len(), 1);
    assert!((21_000..=22_500).contains(&plays[0].0), "{plays:?}");
    // 对照：主人的轮照旧丢（回一句早过时的话不如不回）。
    let stage = run(true);
    assert_eq!(unsaid(&stage), 1);
    assert!(stage.plays().is_empty());
}

#[test]
fn speaking_to_the_ai_during_a_text_round_waits_until_it_is_played() {
    let mut stage = Stage::new(11).player();
    stage.post(0, written("t1", Kind::Named));
    stage.at(100, sentence(1, 1, 3_000));
    // 一句 300 毫秒的话，不够打断；这时后端还没说结束（原来会并进这一轮）。施工 LV-62：开口就停下第 1 句，短的一声以后
    // （800 + 300）从头重播，播完是 4100（原来压低着接着播，3100 播完）。
    stage.at(500, Event::Onset { at: 500 });
    stage.at(800, Event::Quiet { at: 800 });
    stage.at(900, to_ai("l2", 800));
    stage.at(1_000, Event::RoundEnded { round: 1 });
    assert!(
        stage
            .find(|action| matches!(action, Action::Merge { .. }))
            .is_empty(),
        "文字单位的轮不并进"
    );
    assert!(stage.noted(What::Defer));
    stage.until(10_000);
    let got = starts(&stage);
    assert_eq!(got.len(), 2);
    assert_eq!(got[1], (4_100, Reason::Addressed, vec!["l2".to_string()]));
}

#[test]
fn hush_clears_the_queued_units_and_the_owed_thanks() {
    // 排着的单位：主人的一轮占着场时来了两条。
    let mut stage = Stage::new(12).player().backend(200, 3_000, 1);
    stage.at(0, to_ai("l1", 0));
    stage.post(100, written("t1", Kind::Named));
    stage.post(100, paid("m1", &["阿青"]));
    stage.at(200, written("t2", Kind::Named));
    stage.at(1_000, Event::Hush);
    let held = stage.floor.held();
    assert_eq!((held.paid, held.texts), (0, 0));
    stage.at(1_100, ready("t2"));
    stage.until(60_000);
    assert_eq!(lines(&stage), ["l1"]);
    // 欠的补谢：付费的那一轮没说到名字，补谢还在等人声静够时「让它停」。
    let mut stage = Stage::new(12)
        .player()
        .backend(200, 1_000, 1)
        .texts(&["谢谢老板", "嗯"]);
    stage.post(0, paid("m1", &["阿青"]));
    stage.at(1_100, Event::Onset { at: 1_100 });
    stage.at(1_300, Event::Quiet { at: 1_300 });
    stage.until(1_500);
    assert_eq!(stage.floor.held().owed, 1);
    stage.at(1_600, Event::Hush);
    assert_eq!(stage.floor.held().owed, 0);
    stage.until(60_000);
    assert!(
        starts(&stage)
            .iter()
            .all(|(_, reason, _)| *reason != Reason::Thanks)
    );
}

#[test]
fn a_named_head_does_not_wait_for_plain_after_but_a_plain_one_does() {
    let run = |kind: Kind| {
        let mut stage = Stage::new(13).player().backend(200, 1_000, 1);
        stage.post(0, written("t0", Kind::Named));
        stage.until(1_300);
        stage.post(1_300, written("t1", kind));
        stage.until(20_000);
        stage.starts()[1].0
    };
    // 第一个单位的那一句 200 到 1200 播；点名的来了就开，普通的等到 1200 + 4000。
    assert_eq!(run(Kind::Named), 1_300);
    assert_eq!(run(Kind::Plain), 5_200);
}

#[test]
fn an_owner_unit_goes_before_texts_and_thanks_without_waiting_for_the_voice_to_settle() {
    let mut stage = Stage::new(14).player().backend(200, 1_000, 1);
    // 主人的一轮占着场时，文字、付费、主人的单位都好了。
    stage.at(0, to_ai("l1", 0));
    stage.post(100, written("t1", Kind::Named));
    stage.post(100, paid("m1", &[]));
    stage.at(200, follow("M9", Kind::Owner));
    stage.at(200, ready("M9"));
    stage.until(60_000);
    assert_eq!(lines(&stage)[..4], ["l1", "M9", "m1", "t1"]);
    let owner = starts(&stage)[1].clone();
    assert_eq!(owner.1, Reason::Owner);
    // 人声刚结束 200 毫秒也开（文字单位要等 1500 毫秒）。
    let mut stage = Stage::new(14).player().backend(200, 1_000, 1);
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_200, follow("M9", Kind::Owner));
    stage.at(1_200, ready("M9"));
    assert_eq!(
        starts(&stage),
        [(1_200, Reason::Owner, vec!["M9".to_string()])]
    );
    // 这一轮照「回应说话的人」：第一句离人声结束 200～600 毫秒。
    stage.until(10_000);
    let play = stage.plays()[0].0;
    assert!((1_200..=1_600).contains(&play), "{play}");
}

#[test]
fn hush_clears_the_owner_units_too() {
    let mut stage = Stage::new(15).player().backend(200, 3_000, 1);
    stage.at(0, to_ai("l1", 0));
    stage.at(100, follow("M9", Kind::Owner));
    stage.at(1_000, Event::Hush);
    assert_eq!(stage.floor.held().owners, 0);
    stage.at(1_100, ready("M9"));
    stage.until(60_000);
    assert_eq!(lines(&stage), ["l1"]);
}
