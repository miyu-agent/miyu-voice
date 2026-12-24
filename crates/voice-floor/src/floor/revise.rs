//! 人对 AI 说话的一轮还没有出声，人又对 AI 说了一句（施工 LV-83）：后说的话打断前面的进行。
//!
//! 以前写的没有听过这一句，先扣着不播（扣着的不过期），问后端怎么接（[`crate::Action::Merge`] 的 `quiet`）。只有后端知道有
//! 没有在调工具，它说三种（[`Took`]）：
//!
//! - 重来（还在写、写完了还没出声）：这一轮不要了（[`Action::Drop`]，再交「打断这一轮」），马上另开一轮，回的行带全，以前的几句
//!   也在里面。一句接一句地说就一次次重来，不设上限。
//! - 并进来了（在调工具、还没去写）：扣着的等 [`crate::Event::Revise`]：听过这一句又写了新的，扣着的不要；不会再写了，照常
//!   播，不能两头都没有。这时后端说这一轮结束了的（让出场去调工具），挪到一边（[`Action::Park`]），不挡着别的轮。
//! - 排在后面（那一轮不是回说话的人的）：照常播完，再为这一句开一轮。
//!
//! 已经出声的不扣：后端说并不进去的（刚好写完了），那一句排在后面。
//!
//! 人说话开的一轮的头一句，另外要等最近那次人声的话认出来（从人声结束起最多 `merge_wait`）：人接着又说了一句的，常常是刚说
//! 完、还没认出来的那一小段里它就开口了，那样就来不及了。「主人」那一类照旧好了就说（施工 LV-43），不等。

use super::round::{Closing, Ending, Round};
use super::{Floor, POSTS_MAX, note, push_capped};
use crate::{Action, Odd, Reason, Took, What, Why};

/// 以前写的扣着。
#[derive(Debug, Clone, Copy)]
pub(super) struct Hold {
    pub(super) since: u64,
    /// 后端说并进去了：等它说以前写的还要不要。
    pub(super) joined: bool,
}

/// 人说话开的一轮；「主人」那一类里有调工具以后接着说的，是不是回说话的人的由后端认。
fn voiced(reason: Reason) -> bool {
    matches!(
        reason,
        Reason::Addressed | Reason::CutOff | Reason::Unsure | Reason::Owner
    )
}

impl Floor {
    /// 人对 AI 说了一句：正在跑的一轮还没出声的扣着、问后端；能并的并进去；别的排在后面；没有轮就开始。
    pub(super) fn addressed(&mut self, now: u64, line: String, out: &mut Vec<Action>) {
        // 刚要播、还没出声就被这一句的人声留着的，照还没出声的算。
        let quiet = |round: &Round| {
            voiced(round.reason) && round.sounded.is_none() && round.waits.is_none()
        };
        if self.round.is_none()
            && let Some(index) = self.parked.iter().position(quiet)
        {
            self.resume_parked(now, index, out);
        }
        let playing = self.playing.as_ref().map(|playing| playing.round);
        let Some(round) = self.round.as_mut() else {
            self.open(now, Reason::Addressed, vec![line], Vec::new(), 0, out);
            return;
        };
        let id = round.id;
        let quiet = voiced(round.reason) && round.sounded.is_none() && playing != Some(id);
        if !quiet && !round.merges() {
            self.defer(now, line, out);
            return;
        }
        round.to_person = true;
        if round.lines.len() < super::DONE_MAX {
            round.lines.push(line.clone());
        }
        if quiet {
            round.waits = Some(Hold {
                since: now,
                joined: false,
            });
        }
        // 这一句由这一轮回：它之后被这同一次人声打断时，不能当成那次的结果（不然那一轮作废了，这句话没有人回）。
        if self.heard.back().is_some_and(|said| said.is(&line)) {
            self.heard.pop_back();
        }
        push_capped(&mut self.pending.joins, (id, line.clone()), POSTS_MAX);
        out.push(Action::Merge {
            round: id,
            line,
            quiet,
        });
        note(out, What::Merge(id), Why::Running, 0);
    }

    /// 人对 AI 说的一句等正在跑的一轮播完再开始。
    fn defer(&mut self, now: u64, line: String, out: &mut Vec<Action>) {
        if push_capped(&mut self.pending.addressed, (line, now), POSTS_MAX) {
            note(out, What::Ignore, Why::Odd(Odd::TooMany), 0);
        }
        note(out, What::Defer, Why::Running, 0);
    }

    /// 后端说那一句怎么接的：照交出去的先后，一句一个。那一轮已经被打断、「让它停」了的不管。
    pub(super) fn took(&mut self, now: u64, id: u64, how: Took, out: &mut Vec<Action>) {
        let joins = &mut self.pending.joins;
        let Some((_, line)) = joins
            .iter()
            .position(|(round, _)| *round == id)
            .and_then(|at| joins.remove(at))
        else {
            note(out, What::Ignore, Why::Odd(Odd::NotThisRound), 0);
            return;
        };
        let more = joins.iter().any(|(round, _)| *round == id);
        let held = self.waits(id);
        match how {
            Took::In => {
                if let Some(hold) = self.held_round(id).and_then(|round| round.waits.as_mut()) {
                    hold.joined = !more;
                }
                self.set_aside(now, id, out);
            }
            Took::Restart if held => self.restart(now, id, line, out),
            Took::Restart | Took::Later => {
                if let Some(round) = self.held_round(id).filter(|_| !more) {
                    round.free(now);
                }
                self.defer(now, line, out);
            }
        }
    }

    /// 这一轮收尾了，问了后端、还没说怎么接的几句：并不进去了，各自再开；被打断、「让它停」的跟着不管了。
    pub(super) fn unanswered(
        &mut self,
        now: u64,
        id: u64,
        closing: Closing,
        out: &mut Vec<Action>,
    ) {
        let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending.joins)
            .into_iter()
            .partition(|(round, _)| *round == id);
        self.pending.joins = kept.into();
        if closing != Closing::Cut {
            for (_, line) in gone {
                self.defer(now, line, out);
            }
        }
    }

    /// 重来：以前的一轮不要了，另开一轮，回的行带全。
    fn restart(&mut self, now: u64, id: u64, line: String, out: &mut Vec<Action>) {
        if let Some(round) = self.round.take_if(|round| round.id == id) {
            self.parked.push(round);
        }
        // 「主人」那一类的行是单位的编号，不是人说的话。
        let mut lines = self
            .held_round(id)
            .filter(|round| round.reason != Reason::Owner)
            .map(|round| round.lines.clone())
            .unwrap_or_default();
        let more = self.pending.joins.iter().filter(|(round, _)| *round == id);
        for line in std::iter::once(line).chain(more.map(|(_, line)| line.clone())) {
            if !lines.contains(&line) {
                lines.push(line);
            }
        }
        out.push(Action::Drop { round: id });
        self.drop_parked(now, Some(id), Why::Revised, out);
        if self.round.is_none() {
            self.open(now, Reason::Addressed, lines, Vec::new(), 0, out);
        } else {
            for line in lines {
                self.defer(now, line, out);
            }
        }
    }

    /// 并进去了、后端又说这一轮结束了（让出场去调工具）：还有扣着的句子的挪到一边等着，没有的照常收尾。
    pub(super) fn set_aside(&mut self, now: u64, id: u64, out: &mut Vec<Action>) {
        let Some(mut round) = self.round.take_if(|round| {
            round.id == id
                && round.ending != Ending::No
                && round.waits.is_some_and(|hold| hold.joined)
        }) else {
            return;
        };
        if round.queue.is_empty() {
            round.waits = None;
            self.round = Some(round);
            return;
        }
        round.parked_at = now;
        self.parked.push(round);
        self.wait = None;
        out.push(Action::Park { round: id });
        note(out, What::Park(id), Why::Revised, 0);
    }

    /// 编号是 `id` 的那一轮正扣着：以前写的先不播。
    #[must_use]
    pub fn waits(&self, id: u64) -> bool {
        self.round
            .iter()
            .chain(&self.parked)
            .any(|round| round.id == id && round.waits.is_some())
    }

    fn held_round(&mut self, id: u64) -> Option<&mut Round> {
        self.round
            .iter_mut()
            .chain(&mut self.parked)
            .find(|round| round.id == id && round.waits.is_some())
    }

    /// 后端说扣着的怎么办：`keep` 照常播，不然不要了。没扣着的只记一笔。
    pub(super) fn revise(&mut self, now: u64, id: u64, keep: bool, out: &mut Vec<Action>) {
        let Some(round) = self.held_round(id) else {
            note(out, What::Ignore, Why::Odd(Odd::NotThisRound), 0);
            return;
        };
        round.activity = now;
        let since = round.waits.map_or(now, |hold| hold.since);
        round.free(now);
        if keep {
            return;
        }
        let ids: Vec<u64> = round.queue.drain(..).map(|queued| queued.id).collect();
        let waited = now.saturating_sub(since);
        note(out, What::Unsaid(ids.len()), Why::Revised, waited);
        if !ids.is_empty() {
            out.push(Action::Unsaid { ids });
        }
    }

    /// 后端很久都没有说怎么接（事情在路上丢了）：扣着的照常播，那一句等它播完再开。
    pub(super) fn hold_lost(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        if self.hold_due().is_none_or(|due| now < due) {
            return false;
        }
        let Some(id) = self.round.as_ref().map(|round| round.id) else {
            return false;
        };
        while self.pending.joins.iter().any(|(round, _)| *round == id) {
            self.took(now, id, Took::Later, out);
        }
        if let Some(round) = self.held_round(id) {
            round.free(now);
        }
        true
    }

    pub(super) fn hold_due(&self) -> Option<u64> {
        let hold = self.round.as_ref()?.waits.filter(|hold| !hold.joined)?;
        Some(hold.since.saturating_add(self.config.merge_lost))
    }

    /// 人说话开的一轮的头一句最早什么时候播：最近那次人声的话还没认出来的，等它，最多等到人声结束以后 `merge_wait`。
    pub(super) fn first_after(&self, round: &Round) -> u64 {
        let first =
            voiced(round.reason) && round.reason != Reason::Owner && round.sounded.is_none();
        self.voice_end
            .filter(|end| first && self.judged_to < *end)
            .map_or(0, |end| end.saturating_add(self.config.merge_wait))
    }
}

#[cfg(test)]
mod tests;
