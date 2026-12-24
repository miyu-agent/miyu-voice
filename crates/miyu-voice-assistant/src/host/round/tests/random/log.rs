//! 只照看得见的事另外记一份账来对。

use std::collections::{BTreeMap, BTreeSet};

use super::core::{By, Core, Turn};
use super::{Do, Rounds, Tell};
use crate::host::round::{FOREIGN, Respond};

/// 引擎打断它没有。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Cut {
    #[default]
    No,
    /// 打断了，还没轮到宿主做。
    Asked,
    /// 宿主也知道了。
    Known,
}

/// 报给引擎的一轮。
#[derive(Debug, Default)]
struct Round {
    cut: Cut,
    /// 有一句没并进去：引擎当它结束了。
    refused: bool,
    ended: Option<Tell>,
    /// 外面开的：核心的哪一轮；报的时候会话记到了第几号。
    outside: Option<(u64, u64)>,
    /// 换会话以前的。
    old: bool,
}

#[derive(Debug, Default)]
pub(super) struct Log {
    rounds: BTreeMap<u64, Round>,
    texts: BTreeSet<String>,
    /// 去打断的时候，核心在跑的是宿主已经知道的、外面开的一轮：这时还停错就是错了。
    known: Option<u64>,
    /// 打断没打成的那几轮，照会话、核心的轮。
    missed: BTreeSet<(String, u64)>,
    counts: BTreeMap<&'static str, u64>,
}

impl Round {
    /// `turn` 是第 `id` 轮（就是它）的：它的话开的、并进了它的；外面开的那一轮；报外面开的以前就开了的，那时手上那一轮要回
    /// 的归它接着念；接着这些开的。
    fn owns(&self, id: u64, turn: &Turn) -> bool {
        let outside = |(one, until)| {
            let taken = |id: &u64| one < *id && *id <= until && !turn.rounds.is_empty();
            let its = |id: &u64| one == *id || taken(id);
            its(&turn.id) || turn.after.iter().any(its)
        };
        turn.rounds.contains(&id) || self.outside.is_some_and(outside)
    }
}

impl Log {
    pub(super) fn count(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }

    pub(super) fn summary(&self) -> String {
        format!("{:?}", self.counts)
    }

    pub(super) fn opened(&mut self, round: u64) {
        self.count("开");
        let old = self.rounds.insert(round, Round::default());
        assert!(old.is_none());
    }

    pub(super) fn interrupted(&mut self, round: u64) {
        self.count("打断");
        self.rounds.get_mut(&round).unwrap().cut = Cut::Asked;
    }

    /// 宿主知道打断了：之后不开它、不报它写的。
    pub(super) fn gone(&mut self, round: u64) {
        self.rounds.get_mut(&round).unwrap().cut = Cut::Known;
    }

    pub(super) fn switched(&mut self) {
        self.rounds.values_mut().for_each(|one| one.old = true);
    }

    /// 报给引擎的一件事；`core` 是现在的会话。
    pub(super) fn told(&mut self, round: u64, tell: &Tell, core: &Core) {
        if let Tell::Foreign { seq, .. } = tell {
            self.count("外面开的");
            let of = |one: &&Turn| one.by == By::Outside(*seq);
            let turn = turns(core).find(of).map(|one| (one.id, core.seq));
            assert!(turn.is_some(), "{seq} 不是外面开的");
            let going = |one: &Round| !one.old && one.cut == Cut::No && one.ended.is_none();
            let other = self
                .rounds
                .iter()
                .find(|(id, one)| **id > FOREIGN && going(one));
            assert!(other.is_none(), "{other:?} 还没完");
            let new = Round {
                outside: turn,
                ..Round::default()
            };
            assert!(round > FOREIGN && self.rounds.insert(round, new).is_none());
            return;
        }
        let of = self.rounds.get_mut(&round).unwrap();
        if let Tell::Joined { joined, .. } = tell {
            of.refused |= !joined;
            return;
        }
        assert!(of.cut != Cut::Known, "第 {round} 轮打断了，又来 {tell:?}");
        let ends = matches!(tell, Tell::Ended | Tell::Failed | Tell::Stopped);
        assert!(ends || !of.refused, "没并进去，又来 {tell:?}");
        assert_eq!(of.ended, None, "第 {round} 轮已经报过结束，又来 {tell:?}");
        match tell {
            Tell::Text(text) => {
                // `会话/核心的轮/第几段`：是这一轮的话写出来的。
                let turn = text.split('/').nth(1).unwrap().parse().ok();
                let its = |one: &Turn| Some(one.id) == turn && of.owns(round, one);
                let its = text.starts_with(&core.name) && turns(core).any(its);
                assert!(its, "{text} 不是第 {round} 轮的");
                assert!(self.texts.insert(text.clone()), "{text} 报了两次");
                self.count("字");
            }
            Tell::Next | Tell::Working => {}
            how => {
                of.ended = Some(how.clone());
                self.count("结束");
            }
        }
    }

    /// 要去开轮、并进、打断了。
    pub(super) fn issued(&mut self, todo: &Do, cores: &[Core]) {
        match todo {
            Do::Respond(respond) => {
                let known = self.rounds[&respond.round].cut == Cut::Known;
                assert!(!known, "打断了还去开：{respond:?}");
            }
            Do::Interrupt { round, session } => {
                let core = cores.iter().find(|one| one.name == *session).unwrap();
                let its = |one: &Turn| self.rounds[round].owns(*round, one);
                assert!(turns(core).any(its), "{session} 里没有第 {round} 轮");
                let running = core.running.as_ref().map(|one| one.id);
                self.known = running.filter(|id| self.outside(*id).is_some());
            }
            _ => {}
        }
    }

    /// 打断没打成的那一轮，或者接着它开的。
    fn missed(&self, core: &Core, turn: &Turn) -> bool {
        let one = |id: &u64| self.missed.contains(&(core.name.clone(), *id));
        one(&turn.id) || turn.after.iter().any(one)
    }

    /// 报过的、外面开的那一轮。
    fn outside(&self, turn: u64) -> Option<&Round> {
        let its = |one: &&Round| !one.old && one.outside.is_some_and(|(id, _)| id == turn);
        self.rounds.values().find(its)
    }

    /// 一次开轮、并进到了核心：不会同时有两轮在写。
    pub(super) fn arrives(&mut self, respond: &Respond, core: &Core) {
        let Some(running) = core.running.as_ref() else {
            return;
        };
        if self.missed(core, running) {
            // 没打断成，等满了 60 秒也没有结束。
            self.count("开进了停不下来的一轮");
            return;
        }
        if respond.join.is_none() {
            self.count("开进了外面的一轮");
            assert!(running.by != By::Host, "还有一轮在写：{running:?}");
            let known = self.outside(running.id);
            let going = known.is_some_and(|one| one.ended.is_none() && !running.mute);
            assert!(!going, "外面的那一轮还没完：{running:?}");
        } else {
            self.count("并进去了");
            let its = self.rounds[&respond.round].owns(respond.round, running);
            assert!(its || running.by != By::Host, "并错了：{running:?}");
        }
    }

    /// 一次打断到了核心：停的是要停的那一轮。没打成的 `works` 是假。
    pub(super) fn stops(&mut self, round: u64, core: &Core, works: bool) {
        let Some(running) = &core.running else {
            return;
        };
        if !works {
            self.missed.insert((core.name.clone(), running.id));
            return self.count("没打断成");
        }
        let foreign = running.by != By::Host;
        let missed = self.missed(core, running);
        // 换走了的会话里在跑的都停。要回的并进了人要的压缩：打断的时候连压缩一起停，没有别的停法。
        let of = &self.rounds[&round];
        let any = missed || of.old || running.by == By::Compaction;
        let its = (!foreign || round > FOREIGN || any) && of.owns(round, running);
        // 那一轮刚好自己结束，外面又开了一轮（可能连没听到的那几句一起回），还没轮到看：打断的调用没有写是哪一轮，躲不开。
        // 开轮、并进的时候进了外面的，躲得开：看到落在哪里了再打断。
        let direct = running.after.is_empty() && running.rounds.contains(&round);
        let late = foreign && self.known != Some(running.id) && !direct;
        assert!(its || late, "停错了：{round} {running:?}");
        self.count(if its {
            "停下"
        } else {
            "停错了外面刚开的"
        });
    }

    pub(super) fn finish(&mut self, cores: &[Core], rounds: &Rounds) {
        let none = rounds.waiting.is_none() && rounds.running.is_none();
        assert!(none, "卡住了：{rounds:?}");
        for (id, round) in &self.rounds {
            let ended = round.cut != Cut::No || round.ended.is_some();
            assert!(ended, "第 {id} 轮没有报结束");
        }
        // 外面开的都有人管；没打断、没出错的那几轮写的字都报了。
        let core = cores.last().unwrap();
        for turn in turns(core) {
            let its = |(id, one): &(&u64, &Round)| !one.old && one.owns(**id, turn);
            let its: Vec<&Round> = self.rounds.iter().filter(its).map(|(_, one)| one).collect();
            let nobody = matches!(turn.by, By::Outside(_)) && self.outside(turn.id).is_none();
            assert!(!nobody, "没有人管：{turn:?}");
            let well = |one: &&Round| one.cut == Cut::No && one.ended == Some(Tell::Ended);
            for text in (1..=turn.texts).filter(|_| !its.is_empty() && its.iter().all(well)) {
                let text = format!("{}/{}/{text}", core.name, turn.id);
                assert!(self.texts.contains(&text), "{text} 没有报");
            }
        }
    }
}

/// 开过的每一轮。
fn turns(core: &Core) -> impl Iterator<Item = &Turn> {
    core.over.iter().chain(&core.running)
}
