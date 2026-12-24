//! 性质测试（施工单 LV-3 第六节第 1 条的要求）：随机生成一千份事件序列，人声、文字、后端、播放、控制混在一起，后端和播放
//! 有时不按常理来（不回、晚回、回两次、编号不对、不报播完）。检查：
//!
//! - 任何两次「播这一句」之间、人声结束到「播这一句」之间，都满足间隔表（同一轮里句和句之间除外）：回应说话的人，从人声
//!   结束起不少于 200 毫秒；其余从人声和 AI 的声音里结束得晚的那个起，不少于 1000 毫秒，上一轮说了 15 秒以上时不少于 2000。
//! - 有人在说话、或者上一句还在播时不交「播这一句」。
//! - 每一轮都会收尾（结束或者被打断），不会卡住：离和它有关的最后一个事件不超过 80 秒。
//! - `deadline()` 总是晚于现在。
//! - 每一次因为人声打断（停下、让它播完）的时候，这一次人声区间里攒的人声不少于 800 毫秒（施工 LV-6，默认的
//!   `cut_after`）。人一开口就停下的那一句（施工 LV-62，原因记「开口」）不算在这一条里，另外查：只在开口时停，重播离人声
//!   结束不少于 300 毫秒，同一句因为短的一声只重来一次（留着一轮以后不算）。
//! - 换会话（施工 LV-11，`Switch` 也在随机事件里）：`Switch` 以后、下一个交进来的事件以前，不交「开始一轮」；切换以后开始
//!   的轮不回切换以前交进来的行。
//! - 单位（施工 LV-36、LV-70，`units.rs`）：文字先交来等着，场控请了（`Invite`）宿主才写，过一会儿报好，有时撤掉、有时报好以后
//!   又撤、有时很久才撤；后续、主人的一交来就写。检查里照规则另记一份等着的和两类队：场上空了才请，付费的先、点名的一次一条，
//!   普通的等够 4 秒、人声静够、最近那次人声的判断到了（或者等了 3 秒）、把等够的一次全请上；请了的普通的在播出第一句以前听
//!   到攒够 800 毫秒的人声一定收回，收回的只有这一种；不回了（`Late`）的一定是等够 60 秒、收回了 3 次或者等着的超过上限的；
//!   开轮的单位一定是它那一类的队头、报过好、没撤；有请了还没说的单位时别的文字单位、不确定、安静了很久不开、不播。文字只因
//!   为这几样离开；跑完以后场控里留着的和另记的一样多，并且一条都不剩（不会悄悄消失，也不会卡住）。
//!
//! - 被打断以后（施工 LV-76，`cutoff.rs`）：听到了有字的话的那一轮作废，它的句子一句都不再播；不是对 AI 说的另开一轮，回的
//!   是打断它的那几行，静够了、没超过 20 秒、不在「让它停」以后那段时间里、连着不超过 2 次；不开的一定是因为这几样。有它的
//!   时候不请宿主写、自己开口的两种不开。等结果超时、已经接着说了以后才认出来的字也
//!   一样。
//!
//! - 一轮还没出声人又说了一句（施工 LV-83，`revise.rs`）：后端说怎么接以前一句都不播；重来的、不要了的，以前交来的一句都不
//!   播；重来的那一轮行带全；对 AI 说的话每一句都有一轮回它，或者并进了一轮。
//!
//! 听的事件照真的样子来（施工 LV-6）：开口、停顿、接着说、结束都比人声真实的时刻晚到一会儿，带着真实的时刻；人声中间
//! 随机停几下；偶尔带的时刻比到的时刻还晚一点（采样换算的误差，场控要夹住）。

mod check;
mod cutoff;
mod park;
mod revise;
mod units;
mod world;

use crate::{Action, Event};
use check::{check, check_onset, check_rounds, check_switch};
use cutoff::check_cutoff;
use park::check_parked;
use revise::check_revised;
use units::{Queues, check_units};
use world::{Item, World};

/// 这些序列一共用上了各条规则多少次。
#[derive(Debug, Default)]
struct Totals {
    plays: usize,
    rounds: usize,
    switches: usize,
    capped: usize,
    units: usize,
    withdrawn: usize,
    parks: usize,
    onset_holds: usize,
    invited: usize,
    together: usize,
    recalled: usize,
    late: usize,
    cut_offs: usize,
    resumes: usize,
    held_back: usize,
    again: usize,
}

/// 跑一份序列，照模块说明逐条检查，记下用上了各条规则多少次。
fn run(seed: u64, calm: bool, totals: &mut Totals) {
    let mut world = World::new(seed, calm);
    world.script(300_000);
    // 剧本五分钟；攒下的点名、付费一条一条说完要的时候（施工 LV-70 起写一条说一条，原来跑到 900 秒）。
    world.run(2_400_000);
    let problems = check(&world.record);
    assert!(problems.is_empty(), "seed {seed}: {problems:?}");
    let problems = check_rounds(&world.record, 2_300_000);
    assert!(problems.is_empty(), "seed {seed}: {problems:?}");
    let problems = check_switch(&world.record);
    assert!(problems.is_empty(), "seed {seed}: {problems:?}");
    let problems = check_onset(&world.record);
    assert!(problems.is_empty(), "seed {seed}: {problems:?}");
    let problems = check_parked(&world.record, 2_300_000);
    assert!(problems.is_empty(), "seed {seed}: {problems:?}");
    let (problems, opened, resumed) = check_cutoff(&world.record);
    assert!(problems.is_empty(), "seed {seed}: {problems:?}");
    totals.cut_offs += opened;
    let (problems, (held_back, again)) = check_revised(&world.record);
    assert!(problems.is_empty(), "seed {seed}: {problems:?}");
    totals.held_back += held_back;
    totals.again += again;
    totals.resumes += resumed;
    let mut queues = Queues::default();
    let problems = check_units(&world.record, &mut queues);
    assert!(problems.is_empty(), "seed {seed}: {problems:?}");
    let held = world.floor.held();
    assert_eq!(
        [held.waiting, held.paid, held.texts, held.owners],
        queues.lengths(),
        "seed {seed}: 场控里留着的单位和照规则另记的不一样多"
    );
    assert_eq!(queues.lengths(), [0; 4], "seed {seed}: 有文字卡住了");
    assert_eq!(held.cutoff, 0, "seed {seed}: 被打断以后的一轮卡住了");
    totals.units += queues.started;
    totals.withdrawn += queues.withdrawn;
    totals.invited += queues.invited;
    totals.together += queues.together;
    totals.recalled += queues.recalled;
    totals.late += queues.late;
    for (_, item) in &world.record {
        match item {
            Item::In(Event::Switch { .. }) => totals.switches += 1,
            Item::Out(Action::Park { .. }) => totals.parks += 1,
            Item::Out(Action::Capped { .. }) => totals.capped += 1,
            Item::Out(Action::Play { .. }) => totals.plays += 1,
            Item::Out(Action::Start(_)) => totals.rounds += 1,
            Item::Out(Action::Log(note))
                if note.why == crate::Why::Onset && matches!(note.what, crate::What::Hold(_)) =>
            {
                totals.onset_holds += 1;
            }
            _ => {}
        }
    }
}

#[test]
fn a_thousand_random_sequences_never_break_the_gap_table_or_get_stuck() {
    let mut totals = Totals::default();
    for seed in 0..1_000 {
        run(seed, false, &mut totals);
    }
    // 序列要真的用上了这些规则：播了很多句、开始了很多轮。
    assert!(totals.plays > 10_000, "{totals:?}");
    assert!(totals.rounds > 10_000, "{totals:?}");
    assert!(totals.switches > 1_000, "{totals:?}");
    assert!(totals.capped > 100, "{totals:?}");
    // 施工 LV-36：单位真的开了很多轮、真的撤了很多个（施工 LV-70 起普通的几条合成一个单位、等太久的不回，从一万多降到九千多）。
    assert!(totals.units > 9_000, "{totals:?}");
    assert!(totals.withdrawn > 1_000, "{totals:?}");
    // 施工 LV-47：真的有很多轮被人声打断、留着。
    assert!(totals.parks > 1_000, "{totals:?}");
    // 施工 LV-76：真的有很多次听过以后再开一轮，也有没有字、接着说的。
    assert!(totals.cut_offs > 500, "{totals:?}");
    assert!(totals.resumes > 200, "{totals:?}");
    // 施工 LV-83：真的有很多次以前写的扣着、重来。
    assert!(totals.held_back > 200, "{totals:?}");
    assert!(totals.again > 100, "{totals:?}");
    // 施工 LV-62：真的有很多句在人开口时停下。
    assert!(totals.onset_holds > 1_000, "{totals:?}");
    // 施工 LV-70：请了很多次、很多条等太久不回了。
    assert!(totals.invited > 5_000, "{totals:?}");
    assert!(totals.late > 1_000, "{totals:?}");
}

/// 施工 LV-70：上面的序列挤得很，普通的多半等到过期。这一批疏一些、文字多半是普通的：几条合在一起请、写着的时候收回都用得上。
#[test]
fn calmer_sequences_where_plain_texts_get_their_turn_hold_the_same_rules() {
    let mut totals = Totals::default();
    for seed in 0..1_000 {
        run(seed, true, &mut totals);
    }
    assert!(totals.invited > 5_000, "{totals:?}");
    assert!(totals.together > 1_000, "{totals:?}");
    assert!(totals.recalled > 1_000, "{totals:?}");
    assert!(totals.late > 100, "{totals:?}");
}
