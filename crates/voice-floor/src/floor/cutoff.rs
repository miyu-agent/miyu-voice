//! 被打断以后：听完人说了什么，再决定接着说什么（施工 LV-76）。
//!
//! 一轮被攒够 `cut_after` 的人声打断、留着（`park.rs`），等打断它的那句话的结果。分三种：
//!
//! - 判成对 AI 说的：留着的轮作废，照平常为那句话开一轮，之后不再接着说旧的；
//! - 有字，但是不是对 AI 说的（不确定、念弹幕、对别人说的）：留着的轮作废，人声静够以后开一轮 [`Reason::CutOff`]，回的行是打断
//!   它的那几行（开轮以前又听到的也算）：接着说、改口，还是不说，由它听过以后自己定；
//! - 没有字（没认出来、过了 `resume_wait` 还没有结果）：留着的轮照旧原样接着说，多半是杂音。
//!
//! 作废的轮一律交「打断这一轮」，听到了哪里含停下的那一句播到的地方。已经写完、只剩快播完的那一句的不算被打断，让它就地收尾；
//! 刚要播、还没出声的也不算，照旧留着，等轮到了再说（普通的收回重写，`ask.rs`）。
//! 认得慢、等结果超时已经接着说了的，字认出来的那一刻照样停下、作废，再照上面分（只认那一次人声里的话，之后别的话不算）。
//!
//! 要开的这一轮占着被打断的那一轮原来的位置（`start.rs` 的先后；同一类排在它后面的、自己开口的两种、请宿主写文字都等它），只等
//! 人声静够、最近说的话都有了结果，不看聊得正热、`plain_after`、「不确定」的最短间隔，也不算「不确定」的翻倍。「让它停」以
//! 后那段时间里不开；从被打断算起超过 `park_keep` 还没轮到的不开了；人对 AI 说了话、打开「对它说」、「让它停」、换会话也不
//! 开了。它自己又被打断的照同样的规矩再来，最多连着 `cut_max` 次。

use super::park::class;
use super::round::Ending;
use super::voice::Cause;
use super::{Floor, RECENT_MAX, Round, note, push_capped};
use crate::{Action, Reason, What, Why};

/// 听到的一句有字的话。
#[derive(Debug, Clone)]
pub(super) struct Said {
    line: String,
    end: u64,
    /// 判成对 AI 说的。
    ai: bool,
}

/// 被打断以后要开的一轮。
#[derive(Debug, Clone)]
pub(super) struct CutOff {
    /// 回的行：打断它的那几行，照先后。
    pub(super) lines: Vec<String>,
    /// 被打断、作废了的是哪一轮。
    pub(super) round: u64,
    /// 占哪一种原因的位置。
    pub(super) place: Reason,
    /// 连着第几次。
    pub(super) times: u32,
    /// 打断它的那次人声开口的时刻：结束不早于它的话才算进回的行。
    from: u64,
    /// 被打断的时刻。
    pub(super) since: u64,
}

impl CutOff {
    fn add(&mut self, line: &str) {
        if self.lines.len() < RECENT_MAX && !self.lines.iter().any(|known| known == line) {
            self.lines.push(line.to_string());
        }
    }
}

/// 说到一半：出过声，还有没说完的（只剩快播完的那一句的算说完了）。
fn halfway(round: &Round) -> bool {
    round.sounded.is_some() && (round.ending == Ending::No || !round.queue.is_empty())
}

impl Floor {
    /// 一句有字的话判断完了：留着的轮作废（见模块说明）。要并进正在跑的一轮的不记下：那一轮会回它；那一轮之后被这同一次人声
    /// 打断时，不能当成那次的结果（不然那一轮作废了，这句话没有人回）。
    pub(super) fn said(&mut self, now: u64, line: &str, end: u64, ai: bool, out: &mut Vec<Action>) {
        let line = line.to_string();
        let said = Said { line, end, ai };
        push_capped(&mut self.heard, said.clone(), RECENT_MAX);
        self.cut_late(now, end, ai, out);
        // 比那次人声还早的一句不是它的结果。
        let result = self.answers(end).then_some(ai);
        self.cut_result(now, result, out);
        if ai {
            self.pending.cutoff = None;
            if self.round.as_ref().is_some_and(Round::merges) {
                self.heard.pop_back();
            }
        } else if let Some(cut) = self.pending.cutoff.as_mut()
            && end >= cut.from
        {
            cut.add(&said.line);
        }
    }

    /// 打断它的那句话有字了没有：有了就作废留着的轮，不是对 AI 说的记下要再开一轮。`result`：刚判完的那一句就
    /// 是结果，是不是对 AI 说的；刚留着时是 `None`，看前面的半句认出来没有。
    pub(super) fn cut_result(&mut self, now: u64, result: Option<bool>, out: &mut Vec<Action>) {
        let Some(onset) = self.gate.map(|gate| gate.onset) else {
            return;
        };
        let words = || self.heard.iter().filter(|said| said.end >= onset);
        if result.is_none() && words().next().is_none() {
            return;
        }
        let ai = result == Some(true) || words().any(|said| said.ai);
        let (gone, kept): (Vec<Round>, Vec<Round>) = std::mem::take(&mut self.parked)
            .into_iter()
            .partition(halfway);
        self.parked = kept;
        if self.parked.is_empty() {
            self.gate = None;
        }
        for round in &gone {
            self.discard(now, round, Why::Heard, out);
        }
        if let Some(last) = gone.last().filter(|_| !ai) {
            let from = last.late.map_or(onset, |(from, _)| from);
            self.follow_cut(last, from, out);
        }
    }

    /// 结束在 `end` 的一句话是不是留着的轮在等的结果：打断它的那次人声里的，或者上一次等到超时、现在才认出来的。没有留着的
    /// 轮的不是。
    fn answers(&self, end: u64) -> bool {
        self.gate.is_some_and(|gate| {
            end >= gate.onset || self.parked.iter().any(|round| round.was_late(end))
        })
    }

    /// 等结果超时、已经接着说了的那一轮：打断它的那句话这时才认出来，停下、作废。
    fn cut_late(&mut self, now: u64, end: u64, ai: bool, out: &mut Vec<Action>) {
        let late = |round: &&Round| round.sounded.is_some() && round.was_late(end);
        let Some(round) = self.round.as_ref().filter(late).cloned() else {
            return;
        };
        self.cut_off(now, Cause::Heard, out);
        if !ai {
            self.follow_cut(&round, round.late.map_or(end, |(from, _)| from), out);
        }
    }

    /// 作废了的 `cut` 以后要再开一轮，回的是结束不早于 `from` 的话。
    fn follow_cut(&mut self, cut: &Round, from: u64, out: &mut Vec<Action>) {
        let times = cut.cuts + 1;
        let late = cut.parked_at.saturating_add(self.config.park_keep);
        if times > self.config.cut_max || self.hush_until.is_some_and(|until| until >= late) {
            note(out, What::CutOff(cut.id), Why::Late, 0);
            return;
        }
        let mut next = CutOff {
            lines: self
                .pending
                .cutoff
                .take()
                .map(|before| before.lines)
                .unwrap_or_default(),
            round: cut.id,
            place: cut.place,
            times,
            from,
            since: cut.parked_at,
        };
        for said in self
            .heard
            .iter()
            .filter(|said| said.end >= from && !said.ai)
        {
            next.add(&said.line);
        }
        note(out, What::CutOff(next.round), Why::Heard, 0);
        self.pending.cutoff = Some(next);
    }

    /// 被打断以后要开的一轮最早什么时候可以开（假定一直是空档）、占哪一种的位置。
    pub(super) fn cutoff_at(&self) -> Option<(u64, Reason)> {
        let cut = self.pending.cutoff.as_ref()?;
        let at = self
            .settled_at()
            .max(self.heard_from())
            .max(self.hush_until.unwrap_or(0));
        Some((at, cut.place))
    }

    /// 被打断以后要开的一轮还没开：这一种原因的要等它（同一类的、自己开口的两种）。
    pub(super) fn behind_cutoff(&self, reason: Reason) -> bool {
        self.pending.cutoff.as_ref().is_some_and(|cut| {
            matches!(reason, Reason::Unsure | Reason::Silence) || class(reason) == class(cut.place)
        })
    }

    /// 从被打断算起超过 `park_keep` 还没轮到：不开了。
    pub(super) fn expire_cutoff(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        if self.expire_cutoff_due().is_none_or(|due| now < due) {
            return false;
        }
        if let Some(cut) = self.pending.cutoff.take() {
            note(out, What::CutOff(cut.round), Why::Late, 0);
        }
        true
    }

    pub(super) fn expire_cutoff_due(&self) -> Option<u64> {
        let cut = self.pending.cutoff.as_ref()?;
        Some(cut.since.saturating_add(self.config.park_keep))
    }
}

#[cfg(test)]
mod tests;
