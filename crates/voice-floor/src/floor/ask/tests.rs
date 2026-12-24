//! 施工 LV-70：文字先等着，场上空了才请宿主写。普通的先让主播一步（4 秒）、几条合成一个单位、有人说话就收回、等太久的不回；
//! 付费的、点名的不等这几样，但也等 AI 说完；主人的不用请。留着的普通的、点名的一轮 20 秒没轮到就作废。用默认的配置（除非写
//! 明）。

use crate::floor::stage::{Stage, follow, judged, paid, ready, sentence, to_ai, withdraw, written};
use crate::{Action, Event, FloorConfig, Kind, Reason, To, What, Why};

fn stage(seed: u64) -> Stage {
    Stage::with(FloorConfig::default(), seed).player()
}

/// 请宿主写的每一次：时刻和哪几条。
fn invites(stage: &Stage) -> Vec<(u64, Vec<String>)> {
    stage
        .actions
        .iter()
        .filter_map(|(at, action)| match action {
            Action::Invite { ids } => Some((*at, ids.clone())),
            _ => None,
        })
        .collect()
}

/// 收回的每一次：时刻、哪一个、已经开了轮的是哪一轮。
fn recalls(stage: &Stage) -> Vec<(u64, String, Option<u64>)> {
    stage
        .actions
        .iter()
        .filter_map(|(at, action)| match action {
            Action::Recall { id, round } => Some((*at, id.clone(), *round)),
            _ => None,
        })
        .collect()
}

/// 不回了的每一次：时刻和哪几条。
fn lates(stage: &Stage) -> Vec<(u64, Vec<String>)> {
    stage
        .actions
        .iter()
        .filter_map(|(at, action)| match action {
            Action::Late { ids } => Some((*at, ids.clone())),
            _ => None,
        })
        .collect()
}

fn starts(stage: &Stage) -> Vec<(u64, Reason, Vec<String>)> {
    stage
        .starts()
        .into_iter()
        .map(|(at, start)| (at, start.reason, start.lines))
        .collect()
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| (*id).to_string()).collect()
}

/// 有人从 `at` 说到 `at + length`，说完 100 毫秒以后判断到了（不是对 AI 说的）。
fn voice(stage: &mut Stage, at: u64, length: u64) {
    stage.at(at, Event::Onset { at });
    quiet(stage, at + length);
}

/// 说着的人在 `at` 说完，100 毫秒以后判断到了（不是对 AI 说的）。
fn quiet(stage: &mut Stage, at: u64) {
    stage.at(at, Event::Quiet { at });
    stage.at(at + 100, judged(&format!("v{at}"), To::Other, at));
}

#[test]
fn a_plain_text_is_asked_for_once_4_seconds_after_it_came() {
    let mut stage = stage(1);
    stage.at(1_000, written("p1", Kind::Plain));
    assert_eq!(stage.floor.deadline(), Some(5_000));
    stage.until(4_999);
    assert_eq!(invites(&stage), []);
    stage.until(39_000);
    assert_eq!(invites(&stage), [(5_000, ids(&["p1"]))]);
    assert!(stage.starts().is_empty(), "还没写好");
    // 写好了照现在的规矩开轮，回的行是那一条。
    stage.at(39_000, ready("p1"));
    assert_eq!(starts(&stage), [(39_000, Reason::Plain, ids(&["p1"]))]);
}

#[test]
fn if_the_host_speaks_within_the_4_seconds_it_is_asked_for_after_the_voice_settles() {
    let mut stage = stage(2);
    stage.at(1_000, written("p1", Kind::Plain));
    voice(&mut stage, 3_000, 4_000);
    stage.until(8_499);
    assert_eq!(invites(&stage), [], "说完还没静够 1.5 秒");
    stage.until(8_500);
    assert_eq!(invites(&stage), [(8_500, ids(&["p1"]))]);
}

/// 主播说完、静够了，那句话还没认出来：先不请，判断到了（那时它已经记进会话了）的那一刻再请。
#[test]
fn it_waits_for_what_the_host_just_said_to_be_recognized() {
    let mut stage = stage(2);
    stage.at(0, written("p1", Kind::Plain));
    stage.at(3_000, Event::Onset { at: 3_000 });
    stage.at(5_000, Event::Quiet { at: 5_000 });
    stage.until(7_499);
    assert_eq!(invites(&stage), [], "静够 1.5 秒了，还没有结果");
    stage.at(7_500, judged("l1", To::Unsure, 5_000));
    assert_eq!(invites(&stage), [(7_500, ids(&["p1"]))]);

    // 一次人声切成两段分开判断的：只来了前一段的不算。
    let mut stage = self::stage(2);
    stage.at(0, written("p1", Kind::Plain));
    stage.at(3_000, Event::Onset { at: 3_000 });
    stage.at(5_000, Event::Quiet { at: 5_000 });
    stage.at(5_200, judged("l1", To::Other, 4_000));
    stage.until(6_999);
    assert_eq!(invites(&stage), []);
    stage.at(7_000, judged("l2", To::Other, 5_000));
    assert_eq!(invites(&stage), [(7_000, ids(&["p1"]))]);
}

/// 认不出字的一声不会有判断：人声结束以后等满 3 秒就不等了。付费的、点名的不等结果。
#[test]
fn a_sound_that_is_never_recognized_holds_it_for_at_most_3_seconds() {
    let mut stage = stage(2);
    stage.at(0, written("p1", Kind::Plain));
    stage.at(4_500, Event::Onset { at: 4_500 });
    stage.at(5_400, Event::Quiet { at: 5_400 });
    // 4 秒时请过一次，攒够 800 毫秒收回；再请等到 5400 + 3000。
    stage.until(8_399);
    assert_eq!(invites(&stage).len(), 1);
    assert_eq!(stage.floor.deadline(), Some(8_400));
    stage.until(8_400);
    assert_eq!(invites(&stage)[1..], [(8_400, ids(&["p1"]))]);

    let mut stage = self::stage(2);
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, written("n1", Kind::Named));
    assert_eq!(invites(&stage), [(1_100, ids(&["n1"]))]);
}

#[test]
fn only_the_texts_that_waited_long_enough_are_asked_for_together() {
    let mut stage = stage(3);
    stage.at(1_000, written("p1", Kind::Plain));
    stage.at(1_500, written("p2", Kind::Plain));
    voice(&mut stage, 2_000, 1_500);
    // 静够是 5000；第三条 4000 来，那时才 1 秒。
    stage.post(4_000, written("p3", Kind::Plain));
    stage.until(5_499);
    assert_eq!(invites(&stage), [(5_000, ids(&["p1"]))]);

    // 第二条也过了 4 秒的：头两条一起。
    let mut stage = self::stage(3);
    stage.at(1_000, written("p1", Kind::Plain));
    stage.at(1_500, written("p2", Kind::Plain));
    voice(&mut stage, 2_000, 2_500);
    stage.post(5_000, written("p3", Kind::Plain));
    stage.until(6_000);
    assert_eq!(invites(&stage), [(6_000, ids(&["p1", "p2"]))]);
    // 一个单位：照头一条的编号报好，一轮回两条；说完以后再请第三条。
    stage.at(6_500, ready("p1"));
    assert_eq!(starts(&stage), [(6_500, Reason::Plain, ids(&["p1", "p2"]))]);
    stage.at(6_600, sentence(1, 1, 1_000));
    stage.at(6_700, Event::RoundEnded { round: 1 });
    stage.until(30_000);
    let end = stage.plays()[0].0 + 1_000;
    assert_eq!(
        invites(&stage)[1..],
        [(end + 4_000, ids(&["p3"]))],
        "离 AI 说完过了 `plain_after`"
    );
}

#[test]
fn paid_named_and_owner_texts_do_not_wait_4_seconds() {
    for (kind, reason) in [
        (Kind::Paid { words: Vec::new() }, Reason::Paid),
        (Kind::Named, Reason::Named),
    ] {
        let mut stage = stage(4);
        stage.at(1_000, written("t1", kind));
        assert_eq!(invites(&stage), [(1_000, ids(&["t1"]))]);
        stage.at(2_000, ready("t1"));
        assert_eq!(starts(&stage), [(2_000, reason, ids(&["t1"]))]);
    }
    // 主人自己打的字不用请：宿主一到就写，报好就开。
    let mut stage = stage(4);
    stage.at(1_000, written("t1", Kind::Owner));
    stage.at(2_000, ready("t1"));
    assert_eq!(starts(&stage), [(2_000, Reason::Owner, ids(&["t1"]))]);
    assert_eq!(invites(&stage), []);
}

/// AI 正在播的时候来了付费的、点名的、普通的：播完以前一条都不请；播完的那一刻请付费的，它说完请点名的，再说完才是普通的。
#[test]
fn nothing_is_asked_for_while_the_ai_is_speaking() {
    let mut stage = stage(5).backend(200, 2_000, 1);
    stage.post(0, written("t0", Kind::Named));
    stage.post(500, written("p1", Kind::Plain));
    stage.post(600, written("n1", Kind::Named));
    stage.post(700, paid("m1", &[]));
    stage.until(2_199);
    assert_eq!(invites(&stage), [(0, ids(&["t0"]))]);
    stage.until(60_000);
    let ends: Vec<u64> = stage.plays().iter().map(|(at, _)| at + 2_000).collect();
    assert_eq!(
        invites(&stage)[1..],
        [
            (ends[0], ids(&["m1"])),
            (ends[1], ids(&["n1"])),
            (ends[2] + 4_000, ids(&["p1"])),
        ]
    );
    // 写和念不重叠，两句之间照间隔表停。
    for pair in stage.plays().windows(2) {
        assert!(pair[1].0 - (pair[0].0 + 2_000) >= 1_000, "{pair:?}");
    }
}

/// 付费的、点名的不看有没有人在说话：人在说的时候就请，写好了等空档；这期间说话不收回。
#[test]
fn paid_and_named_texts_are_asked_for_during_a_voice_and_never_recalled() {
    for kind in [Kind::Paid { words: Vec::new() }, Kind::Named] {
        let mut stage = stage(6);
        stage.at(0, Event::Onset { at: 0 });
        stage.at(1_000, written("t1", kind));
        assert_eq!(invites(&stage), [(1_000, ids(&["t1"]))]);
        stage.at(2_000, ready("t1"));
        stage.at(5_000, Event::Quiet { at: 5_000 });
        voice(&mut stage, 6_000, 2_000);
        stage.until(9_499);
        assert!(stage.starts().is_empty());
        stage.until(9_500);
        assert_eq!(stage.starts().len(), 1);
        // 开了轮、还没播的时候又有人说话：照旧等人说完再播。
        stage.at(9_600, sentence(1, 1, 1_000));
        voice(&mut stage, 9_700, 2_000);
        stage.until(20_000);
        assert_eq!(stage.plays().len(), 1);
        assert_eq!(recalls(&stage), []);
    }
}

/// 上一个请了的还没说：后来的不请；它撤掉了，当场请下一个。
#[test]
fn one_text_is_written_at_a_time() {
    let mut stage = stage(7);
    stage.at(0, written("n1", Kind::Named));
    stage.at(100, written("n2", Kind::Named));
    stage.at(200, paid("m1", &[]));
    stage.until(9_000);
    assert_eq!(invites(&stage), [(0, ids(&["n1"]))]);
    stage.at(9_000, withdraw("n1"));
    assert_eq!(invites(&stage)[1..], [(9_000, ids(&["m1"]))]);
    stage.at(9_500, withdraw("m1"));
    assert_eq!(invites(&stage)[2..], [(9_500, ids(&["n2"]))]);
}

/// 一条普通的后续写好了、还在等 `plain_after`（这里 20 秒）：付费的照样当场请、先说，后续在它后面；说完了后续照旧等满。
#[test]
fn a_waiting_follow_up_does_not_hold_back_a_paid_text() {
    let mut stage = stage(7).backend(200, 1_000, 1);
    stage.at(
        0,
        Event::Switch {
            plain_after: Some(20_000),
            speak_max: None,
        },
    );
    stage.post(10, written("n1", Kind::Named));
    stage.until(2_000);
    stage.at(2_000, follow("n1+1", Kind::Plain));
    stage.at(2_000, ready("n1+1"));
    stage.post(3_000, paid("m1", &[]));
    assert_eq!(invites(&stage)[1..], [(3_000, ids(&["m1"]))]);
    stage.until(30_000);
    let end = stage.plays()[1].0 + 1_000;
    assert_eq!(
        starts(&stage)[1..],
        [
            (3_000, Reason::Paid, ids(&["m1"])),
            (end + 20_000, Reason::Plain, ids(&["n1+1"])),
        ]
    );
}

/// 请了还没写好的时候，不确定是对谁说的语音不插进来（原来普通的先写好了，静够 1.5 秒就开，排在它前面）。
#[test]
fn an_unsure_line_waits_for_the_text_being_written() {
    let mut stage = stage(8);
    stage.at(0, written("p1", Kind::Plain));
    stage.at(1_000, Event::Onset { at: 1_000 });
    stage.at(4_000, Event::Quiet { at: 4_000 });
    stage.at(4_100, judged("u1", To::Unsure, 4_000));
    stage.until(7_000);
    assert_eq!(invites(&stage), [(5_500, ids(&["p1"]))]);
    assert!(stage.starts().is_empty());
    stage.at(7_000, withdraw("p1"));
    assert_eq!(starts(&stage), [(7_000, Reason::Unsure, ids(&["u1"]))]);
}

#[test]
fn a_voice_of_800_ms_while_it_is_being_written_takes_it_back() {
    let mut stage = stage(9);
    stage.at(0, written("p1", Kind::Plain));
    stage.until(4_000);
    assert_eq!(invites(&stage), [(4_000, ids(&["p1"]))]);
    // 写着的时候来了 1 秒人声：攒够 800 毫秒的那一刻收回。
    stage.at(4_500, Event::Onset { at: 4_500 });
    stage.until(5_299);
    assert_eq!(recalls(&stage), []);
    stage.until(5_300);
    assert_eq!(recalls(&stage), [(5_300, "p1".to_string(), None)]);
    stage.at(5_400, written("p2", Kind::Plain));
    quiet(&mut stage, 5_500);
    // 晚到的报好不算数。
    stage.at(5_600, ready("p1"));
    stage.until(6_999);
    assert!(stage.starts().is_empty());
    // 静够以后再请：新来的那一条还没让够 4 秒，先不带它。
    stage.until(7_000);
    assert_eq!(invites(&stage)[1..], [(7_000, ids(&["p1"]))]);

    // 说得久一点的：说完再请时连同新来的一条。
    let mut stage = self::stage(9);
    stage.at(0, written("p1", Kind::Plain));
    stage.at(4_500, Event::Onset { at: 4_500 });
    stage.at(5_400, written("p2", Kind::Plain));
    quiet(&mut stage, 8_500);
    stage.until(10_000);
    assert_eq!(invites(&stage)[1..], [(10_000, ids(&["p1", "p2"]))]);
    assert_eq!(lates(&stage), []);
}

#[test]
fn a_short_blip_does_not_take_it_back() {
    let mut stage = stage(10);
    stage.at(0, written("p1", Kind::Plain));
    voice(&mut stage, 4_500, 700);
    stage.at(5_300, ready("p1"));
    stage.until(6_700);
    assert_eq!(recalls(&stage), []);
    assert_eq!(starts(&stage), [(6_700, Reason::Plain, ids(&["p1"]))]);
}

/// 写好了、开了轮，第一句还在等间隔的时候有人说话：同样收回，那一轮打断（没播过，什么都没听到）。
#[test]
fn a_round_that_has_not_played_yet_is_taken_back_too() {
    let mut stage = stage(11);
    voice(&mut stage, 0, 500);
    stage.at(600, written("p1", Kind::Plain));
    stage.until(4_600);
    stage.at(4_700, ready("p1"));
    assert_eq!(stage.starts().len(), 1);
    // 后端晚一点才交来第一句，这时有人在说。
    stage.at(4_800, Event::Onset { at: 4_800 });
    stage.at(4_900, sentence(1, 1, 1_000));
    stage.until(5_600);
    assert_eq!(recalls(&stage), [(5_600, "p1".to_string(), Some(1))]);
    assert!(stage.notes().iter().any(|(at, note)| *at == 5_600
        && note.what == What::Interrupt(1)
        && note.why == Why::Recalled));
    quiet(&mut stage, 6_000);
    stage.until(7_500);
    assert_eq!(invites(&stage)[1..], [(7_500, ids(&["p1"]))]);
    assert!(stage.plays().is_empty());
}

/// 同一条收回两次以后还会再请；第三次有人说话就不回了。
#[test]
fn the_third_time_it_is_taken_back_it_is_given_up() {
    let mut stage = stage(12);
    stage.at(0, written("p1", Kind::Plain));
    for (round, onset) in [4_500, 8_000, 12_000].into_iter().enumerate() {
        stage.until(onset - 1);
        assert_eq!(invites(&stage).len(), round + 1);
        assert_eq!(lates(&stage), []);
        voice(&mut stage, onset, 1_000);
    }
    assert_eq!(recalls(&stage).len(), 3);
    assert_eq!(lates(&stage), [(12_800, ids(&["p1"]))]);
    stage.until(60_000);
    assert_eq!(invites(&stage).len(), 3, "不再写");
    assert_eq!(stage.floor.held().waiting, 0);
}

#[test]
fn a_plain_text_that_waited_60_seconds_is_given_up_but_named_and_paid_are_not() {
    let mut stage = stage(13);
    // 一直有人在说：点名的头一条马上请了，占着；普通的、后来的点名、付费的都等着。
    stage.at(0, Event::Onset { at: 0 });
    stage.at(10, written("n0", Kind::Named));
    stage.at(1_000, written("p1", Kind::Plain));
    stage.at(1_000, written("n1", Kind::Named));
    stage.at(1_000, paid("m1", &[]));
    stage.until(60_999);
    assert_eq!(lates(&stage), []);
    stage.until(200_000);
    assert_eq!(lates(&stage), [(61_000, ids(&["p1"]))]);
    assert_eq!(stage.floor.held().waiting, 2);
}

#[test]
fn at_most_6_plain_texts_wait_and_the_oldest_is_given_up() {
    let mut stage = stage(14);
    stage.at(0, Event::Onset { at: 0 });
    for index in 1..=6 {
        stage.at(index * 100, written(&format!("p{index}"), Kind::Plain));
    }
    assert_eq!(lates(&stage), []);
    stage.at(700, written("p7", Kind::Plain));
    assert_eq!(lates(&stage), [(700, ids(&["p1"]))]);
    assert_eq!(stage.floor.held().waiting, 6);
}

/// 「让它停」、换会话：等着的一起清掉（宿主那一头自己推 `dropped`）。
#[test]
fn hush_and_switch_clear_the_waiting_texts() {
    for event in [
        Event::Hush,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    ] {
        let mut stage = stage(15);
        stage.at(0, Event::Onset { at: 0 });
        stage.at(100, written("n1", Kind::Named));
        stage.at(200, written("n2", Kind::Named));
        stage.at(300, written("p1", Kind::Plain));
        stage.at(400, event);
        let held = stage.floor.held();
        assert_eq!((held.waiting, held.texts), (0, 0));
        stage.at(500, Event::Quiet { at: 500 });
        stage.until(35_000);
        assert_eq!(invites(&stage).len(), 1, "只有切换以前的那一次");
        assert_eq!(lates(&stage), []);
    }
}

/// `kind` 的一轮说着的时候被人声打断、留着，那个人一直说：交回舞台和留下的时刻。
fn parked(kind: Option<Kind>) -> (Stage, u64) {
    let mut stage = Stage::new(16).player();
    match kind {
        Some(kind) => stage.post(0, written("t1", kind)),
        None => stage.at(0, to_ai("l1", 0)),
    }
    stage.at(10, sentence(1, 1, 5_000));
    stage.at(20, Event::RoundEnded { round: 1 });
    let onset = stage.plays()[0].0 + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    stage.until(onset + 800);
    assert_eq!(stage.floor.held().parked, 1);
    (stage, onset + 800)
}

#[test]
fn a_parked_plain_or_named_round_is_dropped_after_20_seconds() {
    for kind in [Kind::Plain, Kind::Named] {
        let (mut stage, since) = parked(Some(kind));
        stage.until(since + 19_999);
        assert_eq!(stage.floor.held().parked, 1);
        stage.until(since + 20_000);
        assert_eq!(stage.floor.held().parked, 0);
        assert!(stage.notes().iter().any(|(at, note)| {
            *at == since + 20_000 && note.what == What::Interrupt(1) && note.why == Why::Late
        }));
        stage.at(since + 25_000, Event::Quiet { at: since + 25_000 });
        stage.until(since + 60_000);
        assert_eq!(stage.plays().len(), 1, "不再把旧话说一遍");
    }
}

#[test]
fn a_parked_paid_owner_or_spoken_round_is_not_dropped() {
    for kind in [
        Some(Kind::Paid { words: Vec::new() }),
        Some(Kind::Owner),
        None,
    ] {
        let (mut stage, since) = parked(kind.clone());
        stage.at(since + 50_000, Event::Quiet { at: since + 50_000 });
        stage.until(since + 60_000);
        assert_eq!(stage.plays().len(), 2, "{kind:?}：说完了接着说");
    }
}
