//! 每做完一件事要成立的几条，和走到最后要成立的。

use super::Checks;
use crate::tests::random::note::{Is, Round};
use crate::{NEARLY_MS, Outcome};

impl Checks {
    pub(in crate::tests::random) fn after(
        &mut self,
        now: u64,
        playing: Option<(u64, u64)>,
        idle: bool,
    ) {
        // 有人声就没有在念，除非人声开始的时候剩不到半秒。
        let speaking = self.voices.values().filter(|one| one.ended.is_none());
        if let (Some(since), Some(_)) = (speaking.map(|one| one.since).min(), playing) {
            let nearly = self.ends.is_some_and(|ends| ends < since + NEARLY_MS);
            assert!(nearly, "有人声的时候还在念");
        }
        // 写好了、安静着，不是在念就是重新想了：一直有人说话，次数用完也一定开得了口。
        let last = self.rounds.values().max_by_key(|one| one.order);
        let open = |one: &Round| one.items.iter().any(|id| self.is_open(*id));
        let ready = |one: &&Round| one.is_ready() && open(one) && !self.hearing(now);
        // 作废了要重新想的，先等安静得够久（规则 1）。
        let waited = !idle || now >= self.hushed + self.patience;
        assert!(
            !last.as_ref().is_some_and(ready) || !waited,
            "写好了，不念也不想"
        );
        // 安静得够久，有新的内容就一定在想了；安静期里只看叫它的。
        if idle && !self.hearing(now) && now >= self.retry.max(self.hushed + self.patience) {
            let quiet = self.quiet.is_some();
            let stuck = |(id, outcome): (&u64, &Option<Outcome>)| {
                outcome.is_none() && (!quiet || self.calls.contains(id))
            };
            assert!(!self.outcomes.iter().any(stuck), "卡住了");
        }
        // 手上没有了：最后一轮已经收尾，之后听到的话和它无关。
        let last = self.rounds.values().max_by_key(|one| one.order);
        let behind = last.is_some_and(|one| self.is_behind(one));
        let last = self.rounds.values_mut().max_by_key(|one| one.order);
        if let Some(one) = last.filter(|_| idle) {
            one.is.extend(behind.then_some(Is::Behind));
            one.is.insert(Is::Shut);
        }
        // 账只留用得着的，走几十万步也快。
        self.outcomes.retain(|_, outcome| outcome.is_none());
        self.spoken.retain(|id| self.outcomes.contains_key(id));
        self.anew.retain(|id, _| self.outcomes.contains_key(id));
        let oldest = self.rounds.iter().min_by_key(|(_, one)| one.order);
        if let (Some((&round, _)), true) = (oldest, self.rounds.len() > 8) {
            self.rounds.remove(&round);
        }
    }

    pub(in crate::tests::random) fn finish(&self) {
        assert!(self.outcomes.is_empty(), "{:?} 没有结局", self.outcomes);
    }
}
