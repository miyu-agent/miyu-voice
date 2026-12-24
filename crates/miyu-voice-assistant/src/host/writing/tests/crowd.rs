//! 施工 LV-70 验收第 6 条：随机的「挤着来」。真的引擎心脏（带真的场控）接上真的「在写的回答」，外面的全是假的：主播、弹幕、
//! 快捷键照随机的时候来，核心（开轮、出字、调工具、不说、卡住、被打断）、合成、认字、嘴照动作回应，路上各有随机的耽搁，照先
//! 后不乱。检查：
//!
//! - 每一条收下的文字最后不是说了（播过它那一轮的一句），就是推了恰好一次 `dropped`；不会既没说也没推（悄悄丢掉），也不会推
//!   两次。只有一种例外：它那一轮刚开、一句还没播就被「让它停」、换场景打断的，不推 `dropped`，推的是那一轮的
//!   `round interrupted`（照 LV-43 的约定）。
//! - 剧本完了、再过一段时间，场控和宿主里一条都不剩（不会卡住）。
//! - 说了的、推过 `dropped` 的不再写。
//! - AI 在播的时候没有别的文字在写：核心在写的那一轮回的是请来的文字，播着的就一定是它自己。主播说话开的轮、主播自己打的字、
//!   让出场以后接着写的（后续）不算。
//!
//! - 主播对 AI 说的每一句（施工 LV-83，`speech.rs`）：在它以后才出声的回答都是听过它写的，或者是调工具的退路（那一件后来没
//!   有写出听过它的）；该重来的一轮以前写的一句都不出声；没有一句悄悄没人回。
//! - 请写普通的文字的时候，主播说完了的话都认出来、记进会话了（认了 3 秒还没好的不等）。
//!
//! 合成失败、整轮都是链接这些「一句都念不出来」的另有测试，这里不造。

mod checks;
mod core;
mod fakes;
mod jobs;
mod speech;
mod world;

use world::World;

/// 各种事情一共遇上了多少次：序列真的用上了这些规则。
#[derive(Debug, Default)]
struct Totals {
    said: usize,
    dropped: usize,
    why: std::collections::BTreeMap<String, usize>,
    late: usize,
    cut_before_playing: usize,
    together: usize,
    recalls: usize,
    recalls_of_open_rounds: usize,
    yields: usize,
    refused: usize,
    joins: usize,
    again: usize,
    fresh: usize,
    old: usize,
}

fn run(seed: u64, totals: &mut Totals) {
    let mut world = World::new(seed);
    world.script(240_000, !seed.is_multiple_of(3));
    // 剧本完了再走二十分钟；那一刻正好有一轮「安静了很久」在说的话，再等它说完。
    let mut until = 1_500_000;
    world.run(until);
    while !world.empty() && until < 2_100_000 {
        until += 5_000;
        world.run(until);
    }
    let problems = world.problems();
    assert!(problems.is_empty(), "seed {seed}: {problems:#?}");
    totals.said += world.said.len();
    totals.dropped += world.dropped.len();
    for (why, _) in world.dropped.values() {
        *totals.why.entry(format!("{why:?}")).or_default() += 1;
    }
    totals.late += world.late;
    totals.cut_before_playing += world.cut_before_playing;
    totals.together += world.together;
    totals.recalls += world.recalls;
    totals.recalls_of_open_rounds += world.recalls_of_open_rounds;
    totals.yields += world.core.yields;
    totals.refused += world.refused;
    totals.joins += world.core.joins;
    totals.again += world.speech.again;
    totals.fresh += world.speech.fresh.len();
    totals.old += world.speech.old.len();
}

#[test]
fn every_text_in_a_random_crowd_is_said_or_dropped_exactly_once_and_nothing_gets_stuck() {
    let mut totals = Totals::default();
    for seed in 0..300 {
        run(seed, &mut totals);
    }
    assert!(totals.said > 2_000, "{totals:?}");
    assert!(totals.dropped > 1_000, "{totals:?}");
    assert!(totals.late > 300, "{totals:?}");
    assert!(totals.together > 300, "{totals:?}");
    assert!(totals.recalls > 300, "{totals:?}");
    assert!(totals.recalls_of_open_rounds > 20, "{totals:?}");
    assert!(totals.yields > 300, "{totals:?}");
    // 施工 LV-83：真的有很多次重来、并进去，也有退回去念以前写的。
    assert!(totals.again > 200, "{totals:?}");
    assert!(totals.joins > 50, "{totals:?}");
    assert!(totals.fresh > 1_000, "{totals:?}");
    assert!(totals.old > 5, "{totals:?}");
}
