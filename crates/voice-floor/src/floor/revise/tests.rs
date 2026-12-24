//! 施工 LV-83：一轮还没有出声，人又说了一句：以前写的扣着，后端说重来的另开一轮、行带全，说并进去了的等它说还要不要，说排在
//! 后面的照常播；已经出声的不扣。

use crate::floor::stage::{Stage, judged, sentence, to_ai, written};
use crate::{Action, Event, Kind, Reached, Reason, To, Took, What};

/// 人对 AI 说了一句（1 秒），开了第 1 轮；`from` 起又说了一句（1 秒），这中间第 1 轮交来了一句，`after` 毫秒以后第二句认出来。
fn again(seed: u64, from: u64, after: u64) -> (Stage, u64) {
    let mut stage = Stage::new(seed).player();
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, to_ai("l1", 1_000));
    stage.at(from, Event::Onset { at: from });
    stage.at(from + 300, sentence(1, 1, 1_000));
    let quiet = from + 1_000;
    stage.at(quiet, Event::Quiet { at: quiet });
    stage.at(quiet + after, to_ai("l2", quiet));
    assert!(stage.noted(What::Merge(1)));
    (stage, quiet + after)
}

fn ids(stage: &Stage) -> Vec<u64> {
    stage.plays().iter().map(|(_, id)| *id).collect()
}

fn took(how: Took) -> Event {
    Event::Took { round: 1, how }
}

fn revise(keep: bool) -> Event {
    Event::Revise { round: 1, keep }
}

/// 开了的轮：什么时候、为什么、回哪几行。
fn starts(stage: &Stage) -> Vec<(u64, Reason, String)> {
    let starts = stage.starts().into_iter();
    starts
        .map(|(at, start)| (at, start.reason, start.lines.join(" ")))
        .collect()
}

/// 重来：还在写的、写完了还没出声的都一样，后端一说就打断、另开一轮，回的是两句；以前写的一句没有出声。
#[test]
fn a_round_that_has_not_spoken_starts_over_with_both_lines() {
    for (seed, ended) in [(1, false), (2, true)] {
        let (mut stage, now) = again(seed, 1_500, 700);
        assert_eq!(
            stage.find(|action| matches!(action, Action::Merge { .. })),
            [(
                now,
                Action::Merge {
                    round: 1,
                    line: "l2".to_string(),
                    quiet: true,
                }
            )]
        );
        if ended {
            stage.at(now, Event::RoundEnded { round: 1 });
        }
        stage.at(now + 5, took(Took::Restart));
        let told = stage.find(|action| {
            matches!(
                action,
                Action::Drop { .. } | Action::Interrupt { .. } | Action::Start(_)
            )
        });
        let nothing = Reached {
            done: Vec::new(),
            cut: None,
        };
        assert_eq!(
            told[1..3],
            [
                (now + 5, Action::Drop { round: 1 }),
                (
                    now + 5,
                    Action::Interrupt {
                        round: 1,
                        reached: nothing
                    }
                )
            ]
        );
        assert_eq!(
            starts(&stage)[1..],
            [(now + 5, Reason::Addressed, "l1 l2".to_string())]
        );
        stage.at(now + 1_000, sentence(2, 2, 1_000));
        stage.at(now + 1_010, Event::RoundEnded { round: 2 });
        stage.until(now + 20_000);
        assert_eq!(ids(&stage), [2]);
        assert_eq!(starts(&stage).len(), 2);
    }
}

/// 一句接一句：一次次重来，行越带越多；两句挨着来、后端还没说第一句怎么接的，也只重来一次。
#[test]
fn every_further_line_starts_over_again() {
    let (mut stage, now) = again(3, 1_500, 700);
    stage.at(now + 5, took(Took::Restart));
    for (round, line) in (2..).zip(["l3", "l4", "l5", "l6"]) {
        let at = now + 1_000 * (round - 1);
        stage.at(at, to_ai(line, at));
        let how = Took::Restart;
        stage.at(at + 5, Event::Took { round, how });
    }
    let last = starts(&stage).pop().unwrap();
    assert_eq!(
        (last.1, &last.2[..]),
        (Reason::Addressed, "l1 l2 l3 l4 l5 l6")
    );
    assert!(ids(&stage).is_empty());

    let (mut stage, now) = again(4, 1_500, 700);
    stage.at(now + 2, to_ai("l3", now));
    stage.at(now + 5, took(Took::Restart));
    stage.at(now + 6, took(Took::Restart));
    assert_eq!(
        starts(&stage)[1..],
        [(now + 5, Reason::Addressed, "l1 l2 l3".to_string())]
    );
}

/// 并进去了（在调工具）：以前写的扣着、不过期；听过第二句又写了新的，以前的交出「没说出来」；不会再写了的照常播。
#[test]
fn what_was_written_before_a_tool_waits_for_what_comes_after() {
    for (seed, keep) in [(5, false), (6, true)] {
        let (mut stage, now) = again(seed, 1_500, 700);
        stage.at(now + 5, took(Took::In));
        stage.until(now + 15_000);
        assert!(stage.plays().is_empty());
        assert!(stage.floor.waits(1));
        stage.at(now + 15_000, revise(keep));
        stage.at(now + 15_010, sentence(1, 2, 1_000));
        stage.at(now + 15_020, Event::RoundEnded { round: 1 });
        stage.until(now + 30_000);
        assert_eq!(ids(&stage), if keep { vec![1, 2] } else { vec![2] });
        let unsaid = stage.find(|action| matches!(action, Action::Unsaid { .. }));
        assert_eq!(unsaid.len(), usize::from(!keep));
        assert_eq!(starts(&stage).len(), 1);
    }
}

/// 后端并进去以后说这一轮结束了（让出场去调工具）：挪到一边，工具跑着的时候（多久都行）别人的照说；后来不会再写了，再说以前
/// 的。后端一直没有下文的，十分钟以后作废。
#[test]
fn a_round_that_went_off_to_work_does_not_block_the_stage() {
    for (seed, ended_first) in [(7, true), (8, false)] {
        let (mut stage, now) = again(seed, 1_500, 700);
        let (first, second) = if ended_first {
            (Event::RoundEnded { round: 1 }, took(Took::In))
        } else {
            (took(Took::In), Event::RoundEnded { round: 1 })
        };
        stage.at(now + 5, first);
        assert!(
            !stage.noted(What::Park(1)),
            "还不知道怎么接，或者还没有结束"
        );
        stage.at(now + 6, second);
        assert!(stage.noted(What::Park(1)));
        stage.post(now + 100, written("n1", Kind::Named));
        stage.until(now + 30_000);
        assert_eq!(starts(&stage)[1].1, Reason::Named);
        stage.at(now + 30_000, sentence(2, 2, 1_000));
        stage.at(now + 30_010, Event::RoundEnded { round: 2 });
        stage.until(now + 60_000);
        assert_eq!(ids(&stage), [2]);
        stage.at(now + 60_000, revise(true));
        stage.until(now + 70_000);
        assert_eq!(ids(&stage), [2, 1]);
        assert!(!stage.floor.waits(1));
    }
    let (mut stage, now) = again(9, 1_500, 700);
    stage.at(now + 5, took(Took::In));
    stage.at(now + 6, Event::RoundEnded { round: 1 });
    let keep = stage.floor.config().merge_keep;
    stage.until(now + 6 + keep);
    assert!(stage.noted(What::Interrupt(1)));
    assert_eq!(stage.floor.held().parked, 0);
}

/// 扣着、一句都没有的一轮，并进去以后又结束了：照常收尾。
#[test]
fn a_round_with_nothing_to_keep_just_ends() {
    let mut stage = Stage::new(10).player();
    stage.at(0, to_ai("l1", 0));
    stage.at(1_000, to_ai("l2", 1_000));
    stage.at(1_000, Event::RoundEnded { round: 1 });
    stage.until(2_000);
    assert!(!stage.noted(What::Finish(1)), "还不知道怎么接");
    stage.at(2_000, took(Took::In));
    assert!(stage.noted(What::Finish(1)));
}

/// 排在后面：那一轮不是回说话的人的。照常播完，再为那一句开一轮。后端一直没有说的，5 秒以后也这样。
#[test]
fn a_line_that_has_to_wait_gets_its_own_round_afterwards() {
    for (seed, answered) in [(11, true), (12, false)] {
        let (mut stage, now) = again(seed, 1_500, 700);
        if answered {
            stage.at(now + 5, took(Took::Later));
        }
        stage.at(now + 10, Event::RoundEnded { round: 1 });
        if !answered {
            stage.until(now + 4_999);
            assert!(stage.plays().is_empty());
        }
        stage.until(now + 20_000);
        assert_eq!(ids(&stage), [1]);
        let starts = starts(&stage);
        assert_eq!((starts[1].1, &starts[1].2[..]), (Reason::Addressed, "l2"));
        assert!(starts[1].0 > stage.plays()[0].0 + 900);
    }
}

/// 「主人」那一类（调完工具接着说的）还没出声也能重来：它的行是单位的编号，重来的那一轮只带人说的那一句。
#[test]
fn a_follow_up_that_has_not_spoken_starts_over_with_the_spoken_line_only() {
    let mut stage = Stage::new(13).player();
    stage.at(
        0,
        Event::Follow {
            id: "R1+1".to_string(),
            kind: Kind::Owner,
        },
    );
    stage.at(
        10,
        Event::Ready {
            id: "R1+1".to_string(),
        },
    );
    assert_eq!(starts(&stage), [(10, Reason::Owner, "R1+1".to_string())]);
    stage.at(100, to_ai("l2", 100));
    stage.at(110, took(Took::Restart));
    assert_eq!(
        starts(&stage)[1..],
        [(110, Reason::Addressed, "l2".to_string())]
    );
}

/// 已经出声了：不扣。后端刚好写完了、并不进去的，排在后面，那一句不丢；那时说重来也一样。
#[test]
fn a_round_that_is_already_speaking_is_not_held_back() {
    for (seed, how) in [(14, Took::Later), (15, Took::Restart)] {
        let mut stage = Stage::new(seed).player();
        stage.at(0, to_ai("l1", 0));
        stage.at(100, sentence(1, 1, 3_000));
        stage.at(110, sentence(1, 2, 1_000));
        stage.until(1_500);
        assert_eq!(ids(&stage), [1]);
        stage.at(1_500, to_ai("l2", 1_500));
        assert!(!stage.floor.waits(1));
        stage.at(1_502, Event::RoundEnded { round: 1 });
        stage.at(1_505, took(how));
        stage.until(20_000);
        assert_eq!(ids(&stage), [1, 2]);
        assert_eq!(starts(&stage)[1].2, "l2");
    }
}

/// 刚要播、一个字还没出来，人又开口说了一句：那一轮照还没出声的算，重来。
#[test]
fn a_round_stopped_before_its_first_sound_starts_over_too() {
    let mut stage = Stage::new(16);
    stage.at(0, to_ai("l1", 0));
    stage.at(100, sentence(1, 1, 3_000));
    let (played, _) = {
        stage.until(1_000);
        stage.plays()[0]
    };
    // 播放那一头还没报开始播。
    let onset = played + 10;
    stage.at(onset, Event::Onset { at: onset });
    stage.until(onset + 1_500);
    assert!(stage.noted(What::Park(1)));
    let quiet = onset + 1_500;
    stage.at(quiet, Event::Quiet { at: quiet });
    stage.at(quiet + 700, to_ai("l2", quiet));
    stage.at(quiet + 705, took(Took::Restart));
    assert_eq!(
        starts(&stage)[1..],
        [(quiet + 705, Reason::Addressed, "l1 l2".to_string())]
    );
    stage.until(quiet + 20_000);
    assert_eq!(ids(&stage), [1]);
}

/// 「让它停」以后才说怎么接的：不管了。
#[test]
fn an_answer_that_comes_after_hush_is_ignored() {
    let (mut stage, now) = again(17, 1_500, 700);
    stage.at(now + 2, Event::Hush);
    stage.at(now + 5, took(Took::Restart));
    stage.until(now + 10_000);
    assert_eq!(starts(&stage).len(), 1);
}

/// 头一句等最近那次人声的话认出来：人刚说完第二句、还没认出来的时候不开口。一直没有认出字的，从人声结束起最多等 1.2 秒；认出来
/// 不是对它说的不用等满；没有再出过声的不等。
#[test]
fn the_first_sentence_waits_for_what_was_just_said() {
    let (stage, now) = again(18, 1_500, 1_100);
    assert_eq!(now, 3_600);
    assert!(stage.plays().is_empty(), "等着认的时候没有开口");
    assert!(stage.floor.waits(1));

    for (seed, known, at) in [(19, None, 3_000), (20, Some(2_500), 2_500)] {
        let mut stage = Stage::new(seed).player();
        stage.at(0, Event::Onset { at: 0 });
        stage.at(1_000, Event::Quiet { at: 1_000 });
        stage.at(1_100, to_ai("l1", 1_000));
        stage.at(1_500, Event::Onset { at: 1_500 });
        stage.at(1_600, sentence(1, 1, 1_000));
        stage.at(1_800, Event::Quiet { at: 1_800 });
        if let Some(known) = known {
            stage.at(known, judged("l2", To::Other, 1_800));
        }
        stage.until(20_000);
        assert_eq!(stage.plays(), [(at, 1)]);
    }
}
