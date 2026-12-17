//! 施工单 LV-3 第六节：说之前停多久。回应刚说完的人 200 到 600 毫秒、来晚了立刻播、打断以后不会零间隔、另一轮
//! 1000 到 2500 毫秒、上一轮长时 2000 到 4000 毫秒；一千个种子都落在范围里，并且不是同一个数。

use crate::floor::stage::{Stage, sentence, to_ai, written};
use crate::{Action, Event, Kind, Reason};

/// 甲在 0～1000 毫秒对 AI 说了一句，判断在 1100 毫秒到；后端在 `arrive` 交来第一句。交回舞台和第一句开播的时间。
fn reply(seed: u64, arrive: u64) -> (Stage, u64) {
    let mut stage = Stage::new(seed).player();
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, to_ai("l1", 1_000));
    stage.at(1_100, Event::RoundStarted { round: 1 });
    stage.at(arrive, sentence(1, 1, 1_500));
    stage.until(arrive + 5_000);
    let first = stage.plays().first().map(|(at, _)| *at).expect("a play");
    (stage, first)
}

#[test]
fn someone_talking_to_the_ai_starts_a_round_at_once_and_it_answers_after_200_to_600_ms() {
    let (stage, first) = reply(7, 1_150);
    let starts = stage.starts();
    assert_eq!(starts.len(), 1);
    assert_eq!(starts[0].0, 1_100, "开始一轮就在判断到的那一刻");
    assert_eq!(starts[0].1.reason, Reason::Addressed);
    assert_eq!(starts[0].1.lines, ["l1"]);
    assert!((1_200..=1_600).contains(&first), "第一句在 {first}");
}

#[test]
fn a_first_sentence_that_comes_late_plays_at_once() {
    // 人声结束后 2 秒才交来：间隔早就过了，立刻播。
    let (_, first) = reply(7, 3_000);
    assert_eq!(first, 3_000);
}

#[test]
fn a_thousand_seeds_give_replies_inside_200_to_600_ms_and_not_all_the_same() {
    let gaps: Vec<u64> = (0..1_000)
        .map(|seed| reply(seed, 1_050).1 - 1_000)
        .collect();
    assert!(gaps.iter().all(|gap| (200..=600).contains(gap)), "{gaps:?}");
    assert!(distinct(&gaps) > 100, "only {} distinct", distinct(&gaps));
}

/// AI 在回甲的话（第 1、2 句各 3 秒，第 3 句排着），第 2 句播到一半甲又开口、说了 2 秒，打断以后甲的话判断成对 AI，
/// 后端马上交来新一轮的第一句；中间还来了旧那一轮的一句。交回舞台、甲第二次说完的时间。
fn interrupted(seed: u64) -> (Stage, u64) {
    let mut stage = Stage::new(seed).player();
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, to_ai("l1", 1_000));
    stage.at(1_150, sentence(1, 1, 3_000));
    stage.at(1_160, sentence(1, 2, 3_000));
    stage.at(1_170, sentence(1, 3, 3_000));
    stage.until(4_000);
    let first = stage.plays()[0].0;
    let onset = first + 4_000;
    stage.at(onset, Event::Onset { at: onset });
    stage.until(onset + 1_000);
    stage.at(onset + 1_005, sentence(1, 4, 1_000));
    let quiet = onset + 2_000;
    stage.at(quiet, Event::Quiet { at: quiet });
    stage.at(quiet + 10, to_ai("l2", quiet));
    stage.at(quiet + 20, sentence(2, 5, 1_000));
    stage.until(quiet + 6_000);
    (stage, quiet)
}

#[test]
fn after_an_interruption_the_next_sentence_never_follows_with_no_gap() {
    for seed in 0..1_000 {
        let (stage, quiet) = interrupted(seed);
        // 施工 LV-47：第 1 轮被人声打断留着（不交打断），甲对 AI 说的那一轮先回。
        let parks = stage.find(|action| matches!(action, Action::Park { round: 1 }));
        assert_eq!(parks.len(), 1, "seed {seed}");
        let plays = stage.plays();
        let ids: Vec<u64> = plays.iter().map(|(_, id)| *id).collect();
        // 第 2 句（被打断的）、第 3 句（排着的）、第 4 句（留着的那一轮晚到的）等第 2 轮回完再说（这里第 2 轮一直没结束）；新一轮
        // 的第一句离人声结束不少于 200 毫秒。
        assert_eq!(ids, [1, 2, 5], "seed {seed}");
        let gap = plays[2].0 - quiet;
        assert!((200..=600).contains(&gap), "seed {seed}: gap {gap}");
    }
}

/// 两批点名叫 AI 的文字：第一批开始的一轮出两句、每句 `length` 毫秒；第二批在第一轮说话时来。交回第二轮的第一句离
/// 第一轮最后一句播完多久。（普通的文字另有「离 AI 上次说完 4 秒」那一条，见下面那个测试。）
fn two_batches(seed: u64, length: u64, kind: &Kind) -> u64 {
    let mut stage = Stage::new(seed).player().backend(300, length, 2);
    stage.post(0, written("a", kind.clone()));
    stage.post(1_000, written("b", kind.clone()));
    stage.until(4 * length + 30_000);
    let ends: Vec<u64> = stage
        .events
        .iter()
        .filter(|(_, event)| matches!(event, Event::PlayEnded { id: 2 }))
        .map(|(at, _)| *at)
        .collect();
    let plays = stage.plays();
    assert_eq!(plays.len(), 4, "{plays:?}");
    assert_eq!(stage.starts().len(), 2);
    plays[2].0 - ends[0]
}

#[test]
fn the_next_round_waits_1000_to_2500_ms_or_2000_to_4000_after_a_long_one() {
    let short: Vec<u64> = (0..1_000)
        .map(|seed| two_batches(seed, 2_000, &Kind::Named))
        .collect();
    assert!(
        short.iter().all(|gap| (1_000..=2_500).contains(gap)),
        "{short:?}"
    );
    assert!(distinct(&short) > 100);
    // 两句各 8 秒，上一轮连续说了 16 秒。
    let long: Vec<u64> = (0..1_000)
        .map(|seed| two_batches(seed, 8_000, &Kind::Named))
        .collect();
    assert!(
        long.iter().all(|gap| (2_000..=4_000).contains(gap)),
        "{long:?}"
    );
    assert!(distinct(&long) > 100);
}

#[test]
fn consecutive_plain_batches_also_wait_four_seconds_after_the_ai() {
    // 第 4 种要离 AI 上次说完 4 秒才开始，加上后端出第一句的 300 毫秒，第二轮的第一句离上一句播完 4300 毫秒：
    // 这一条压过间隔表的 1000 到 2500（施工单第三节两条规则在这里不能同时满足，交回时写明了）。
    assert_eq!(two_batches(3, 2_000, &Kind::Plain), 4_300);
}

fn distinct(values: &[u64]) -> usize {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    sorted.len()
}
