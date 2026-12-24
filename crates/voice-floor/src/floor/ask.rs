//! 请宿主写（施工 LV-70）：文字交来先等着，场上空了才交 [`Action::Invite`] 请宿主去写；写和念一前一后，不再先写好存着。
//!
//! 场上空了：没有正在跑的一轮、没有在播、没有留着的轮，人对 AI 说的话、被打断以后要开的一轮（施工 LV-76）、欠的补谢、主人的
//! 单位、上一个请了的都说完了。写好了的后续还在等空档（人声、聊得正热、`plain_after`）的不算占着场：请了的先说，它排在后
//! 面，不然一条普通的后续能把付费的挡很久。这时付费的先（照交来的先后，一次一条，不看有没有人在说话），再是点名的（同样一次
//! 一条）和普通的（两种里先交来的先）。普通的另外要：现在就能开普通的一轮（没有人声、静够 `settle`、不在聊得正热、离 AI 上
//! 次说完过了 `plain_after`、不在「让它停」以后那段时间里），最近那次人声说的话有了结果（收到结束不早于它的判断，或者它结束
//! 以后过了 `resume_wait` 还没有：等它认出来、记进会话，宿主写的时候模型才看得到主播刚说了什么），并且最早的那一条交来过了
//! `give_way`（先让主播一步）；一次请的是交来过了 `give_way` 的全部，合成一个单位，编号用最早那一条的。请了的成了队里的一个
//! 单位（`units.rs`），宿主写出话来报好、写不出来的撤掉。
//!
//! 普通的请了以后、第一句播出去以前，有人说话攒够 `cut_after`：收回（[`Action::Recall`]），这几条回来接着等，下一次和新来的一起
//! 请（那时主播可能已经自己回过了）。同一条收回超过 `recall_max` 次的、交来超过 `plain_keep` 还没请的、等着的普通的超过
//! `plain_max` 条时最早的：不回了，交 [`Action::Late`]。付费的、点名的不收回、不过期。

use super::round::{Closing, Round};
use super::start::Pending;
use super::units::Unit;
use super::{Floor, POSTS_MAX, note};
use crate::{Action, Kind, Odd, Reached, Reason, What, Why};

/// 交来了、还没请宿主写的一条文字。
#[derive(Debug, Clone)]
pub(super) struct Waiting {
    /// 编号。
    pub(super) id: String,
    /// 种类（付费的带着整理过的词）。
    pub(super) kind: Kind,
    /// 交来的时刻。
    pub(super) came: u64,
    /// 收回过几次。
    pub(super) recalls: u32,
}

impl Waiting {
    fn plain(&self) -> bool {
        matches!(self.kind, Kind::Plain)
    }
}

impl Pending {
    /// 队里请了宿主写、还没开轮的那个单位（最多一个：上一个说完了才请下一个）。
    pub(super) fn asked(&self) -> Option<&Unit> {
        self.paid
            .iter()
            .chain(&self.texts)
            .find(|unit| !unit.asked.is_empty())
    }

    /// 这一种原因要开的单位在它那一类队里的位置：请了的先说；没有请了的是队头。请了的在另一类里的话，这一类都等着，是 `None`。
    pub(super) fn head(&self, reason: Reason) -> Option<usize> {
        let paid = reason == Reason::Paid;
        let queue = if paid { &self.paid } else { &self.texts };
        match self.asked() {
            Some(asked) if matches!(asked.kind, Kind::Paid { .. }) != paid => None,
            Some(_) => queue.iter().position(|unit| !unit.asked.is_empty()),
            None => (!queue.is_empty()).then_some(0),
        }
    }

    /// 等着请的普通的里最早的一条交来的时刻。
    fn first_plain(&self) -> Option<u64> {
        self.waiting
            .iter()
            .find(|line| line.plain())
            .map(|line| line.came)
    }
}

impl Floor {
    /// 一条文字排进等着的。付费的、点名的各最多 [`POSTS_MAX`] 条，普通的最多 `plain_max` 条，超过的丢最早的（交 `Late`）。
    pub(super) fn wait_line(&mut self, line: Waiting, out: &mut Vec<Action>) {
        self.pending.waiting.push_back(line);
        self.trim_waiting(out);
    }

    fn trim_waiting(&mut self, out: &mut Vec<Action>) {
        let plain = std::mem::discriminant(&Kind::Plain);
        let named = std::mem::discriminant(&Kind::Named);
        let paid = std::mem::discriminant(&Kind::Paid { words: Vec::new() });
        for (kind, limit) in [
            (paid, POSTS_MAX),
            (named, POSTS_MAX),
            (plain, self.config.plain_max),
        ] {
            let is = |line: &Waiting| std::mem::discriminant(&line.kind) == kind;
            let count = self.pending.waiting.iter().filter(|line| is(line)).count();
            let mut over = count.saturating_sub(limit);
            let gone = self.take_waiting(|line| {
                let drop = over > 0 && is(line);
                over -= usize::from(drop);
                drop
            });
            late(gone, Why::Odd(Odd::TooMany), out);
        }
    }

    /// 从等着的里拿掉满足 `pick` 的，照先后交回。
    fn take_waiting(&mut self, mut pick: impl FnMut(&Waiting) -> bool) -> Vec<Waiting> {
        let mut gone = Vec::new();
        for line in std::mem::take(&mut self.pending.waiting) {
            if pick(&line) {
                gone.push(line);
            } else {
                self.pending.waiting.push_back(line);
            }
        }
        gone
    }

    /// 场上空了没有（见模块说明）：空了才请。
    fn stage_empty(&self) -> bool {
        let pending = &self.pending;
        self.round.is_none()
            && self.playing.is_none()
            && self.parked.iter().all(|round| round.waits.is_some())
            && !pending.has_addressed()
            && pending.owed.is_empty()
            && pending.owners.is_empty()
            && pending.asked().is_none()
            && pending.cutoff.is_none()
    }

    /// 普通的最早什么时候可以请（假定一直是空档）；没有等着的普通的是 `None`。
    fn plain_ask_at(&self) -> Option<u64> {
        let came = self.pending.first_plain()?;
        Some(
            came.saturating_add(self.config.give_way)
                .max(self.plain_from())
                .max(self.heard_from()),
        )
    }

    /// 最近那次人声说的话最早什么时候算有了结果：判断收到了、没有过人声的是 0，还没有的是它结束以后过了 `resume_wait`。一次人声
    /// 可能切成几段分开判断，所以要最后那一段的（结束不早于人声结束）。
    pub(super) fn heard_from(&self) -> u64 {
        self.voice_end
            .filter(|end| self.judged_to < *end)
            .map_or(0, |end| end.saturating_add(self.config.resume_wait))
    }

    /// 现在能请宿主写下一个：场上空了，有付费的、点名的，或者普通的到了时候。
    pub(super) fn can_ask(&self, now: u64) -> bool {
        self.stage_empty()
            && (self.pending.waiting.iter().any(|line| !line.plain()) || self.plain_due(now))
    }

    /// 普通的到了时候（见 [`Floor::plain_ask_at`]），这时没有人在说话。
    fn plain_due(&self, now: u64) -> bool {
        self.voice.is_none() && self.plain_ask_at().is_some_and(|at| at <= now)
    }

    /// 没有排在文字前面的能开的时候：场上空了就请宿主写下一个。
    pub(super) fn ask(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        if !self.stage_empty() {
            return false;
        }
        let paid = |line: &Waiting| matches!(line.kind, Kind::Paid { .. });
        let named = |line: &Waiting| matches!(line.kind, Kind::Named);
        let waiting = &self.pending.waiting;
        let named_came = waiting
            .iter()
            .find(|line| named(line))
            .map(|line| line.came);
        let plain_came = self.pending.first_plain().filter(|_| self.plain_due(now));
        let mut one = true;
        let (reason, lines) = if waiting.iter().any(paid) {
            let lines = self.take_waiting(|line| paid(line) && std::mem::take(&mut one));
            (Reason::Paid, lines)
        } else if let Some(came) = named_came
            && plain_came.is_none_or(|plain| came <= plain)
        {
            let lines = self.take_waiting(|line| named(line) && std::mem::take(&mut one));
            (Reason::Named, lines)
        } else if plain_came.is_some() {
            let give_way = self.config.give_way;
            let lines =
                self.take_waiting(|line| line.plain() && line.came.saturating_add(give_way) <= now);
            (Reason::Plain, lines)
        } else {
            return false;
        };
        let Some(first) = lines.first() else {
            return false;
        };
        let waited = now.saturating_sub(first.came);
        let ids: Vec<String> = lines.iter().map(|line| line.id.clone()).collect();
        let unit = Unit {
            id: first.id.clone(),
            kind: first.kind.clone(),
            ready: None,
            asked: lines,
        };
        match reason {
            Reason::Paid => self.pending.paid.push_back(unit),
            _ => self.pending.texts.push_back(unit),
        }
        let count = ids.len();
        out.push(Action::Invite { ids });
        note(out, What::Invite(count), Why::Rule(reason), waited);
        true
    }

    /// 空档一直持续下去的话，最早什么时候请普通的（付费的、点名的场上一空就请，不用等到点）。
    pub(super) fn ask_due(&self) -> Option<u64> {
        if self.voice.is_some() || !self.stage_empty() {
            return None;
        }
        self.plain_ask_at()
    }

    /// 普通的、请来的一轮，第一句还没出声（刚交出去、一出声以前就停下了的也算，施工 LV-76）。
    fn unplayed(&self, round: &Round) -> bool {
        let playing = self
            .playing
            .as_ref()
            .is_some_and(|playing| playing.round == round.id);
        round.reason == Reason::Plain
            && round.sounded.is_none()
            && !playing
            && !round.asked.is_empty()
    }

    /// 有没有能收回的：请了、还没播出第一句的普通的。
    pub(super) fn recallable(&self) -> bool {
        self.pending
            .asked()
            .is_some_and(|unit| matches!(unit.kind, Kind::Plain))
            || self
                .round
                .as_ref()
                .is_some_and(|round| self.unplayed(round))
    }

    /// 人声攒够了 `cut_after`（`heard`）：请了、还没播出第一句的普通的收回，这几条回来接着等。已经开了轮的那一轮一起打断。
    pub(super) fn recall(&mut self, now: u64, heard: u64, out: &mut Vec<Action>) {
        let mut back: Vec<(String, Vec<Waiting>)> = Vec::new();
        let queued = std::mem::take(&mut self.pending.texts);
        for unit in queued {
            if matches!(unit.kind, Kind::Plain) && !unit.asked.is_empty() {
                back.push((unit.id, unit.asked));
            } else {
                self.pending.texts.push_back(unit);
            }
        }
        let unplayed = self
            .round
            .as_ref()
            .is_some_and(|round| self.unplayed(round));
        if let Some(mut round) = self.round.take_if(|_| unplayed) {
            let asked = std::mem::take(&mut round.asked);
            let id = asked
                .first()
                .map_or_else(String::new, |line| line.id.clone());
            // 先说收回哪一个，再打断它那一轮：头脑那一头知道这一轮是收回的，不是说到一半被人打断。
            out.push(Action::Recall {
                id,
                round: Some(round.id),
            });
            out.push(Action::Interrupt {
                round: round.id,
                reached: Reached::default(),
            });
            note(out, What::Interrupt(round.id), Why::Recalled, heard);
            self.close(now, &round, Closing::Cut, out);
            self.come_back(now, asked, heard, out);
        }
        for (id, asked) in back {
            out.push(Action::Recall { id, round: None });
            self.come_back(now, asked, heard, out);
        }
    }

    /// 收回的几条：没超过次数、没超过时候的回到等着的（照交来的先后），别的不回了。
    fn come_back(&mut self, now: u64, lines: Vec<Waiting>, heard: u64, out: &mut Vec<Action>) {
        note(out, What::Recall(lines.len()), Why::Persisted, heard);
        let (keep, most) = (self.config.plain_keep, self.config.recall_max);
        let (gone, kept): (Vec<Waiting>, Vec<Waiting>) = lines
            .into_iter()
            .map(|line| Waiting {
                recalls: line.recalls.saturating_add(1),
                ..line
            })
            .partition(|line| line.recalls > most || line.came.saturating_add(keep) <= now);
        late(gone, Why::Late, out);
        self.pending.waiting.extend(kept);
        self.pending
            .waiting
            .make_contiguous()
            .sort_by_key(|line| line.came);
        self.trim_waiting(out);
    }

    /// 等着的普通的交来超过 `plain_keep`：不回了。
    pub(super) fn expire_waiting(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        let keep = self.config.plain_keep;
        let gone = self.take_waiting(|line| line.plain() && line.came.saturating_add(keep) <= now);
        let some = !gone.is_empty();
        late(gone, Why::Late, out);
        some
    }

    pub(super) fn expire_waiting_due(&self) -> Option<u64> {
        let came = self.pending.first_plain()?;
        Some(came.saturating_add(self.config.plain_keep))
    }
}

/// 这几条不回了。
fn late(lines: Vec<Waiting>, why: Why, out: &mut Vec<Action>) {
    if lines.is_empty() {
        return;
    }
    let count = lines.len();
    out.push(Action::Late {
        ids: lines.into_iter().map(|line| line.id).collect(),
    });
    note(out, What::Late(count), why, 0);
}

#[cfg(test)]
mod tests;
