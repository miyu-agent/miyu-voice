//! 什么时候开始一轮（施工单第三节的先后）。
//!
//! 1. 有人用语音对 AI 说话：判断一到就开始；正有一轮在跑时交「并进这一轮」。那一轮的后端已经说完、只剩没播完的句子时，
//!    等它播完立刻开始（不并进一个已经结束的轮）。
//!    正在跑的是文字单位的轮或者补上名字的轮时不并进（它播的是宿主存好的句子，那一轮模型往往早写完了），排着等它播完
//!    （施工 LV-36）。
//!
//! 文字先等着，场上空了才请宿主写（施工 LV-70，`ask.rs`）；请了的、宿主建的后续是一个个单位（施工 LV-36，`units.rs`），宿主
//! 报好了才能开，一个单位一轮。各类各自只看队头，队头没好就等，不越过它开同一类后面的；不过期。请了还没说的那个单位先说：别的
//! 文字单位（后续）、不确定的语音、安静了很久都等它，所以念着的时候没有别的文字在写。主人的单位（施工 LV-43，宿主建的后续）
//! 一个队，排在补谢和所有文字单位前面，队头好了就开（不看人声静够、聊得正热、「让它停」以后那段时间）。
//!
//! 2. 付费队的队头：下一个空档；聊得正热时等着，最多等到它报好以后 20 秒（这个上限不压过「人声静够」）。
//! 3. 文字队（点名和普通照交来的先后）的队头：下一个空档、不在聊得正热。队头是普通的，另外要离 AI 上次说完已经过了
//!    `plain_after`（换会话时可以换这个数，施工 LV-17），并且不在「让它停」以后的那段时间里；点名的不看这两条。
//!
//! 第 2、3 种和「补上名字」的那一轮，除了各自的条件，还要最近一次人声结束到现在不少于 [`crate::FloorConfig::settle`]
//! （1.5 秒；从来没有过人声的算满足），免得人说话中间一小段停顿就被当成空档。
//! 4. 不确定是对谁说的语音：人声结束 2 秒以后仍然是空档；两次之间主动时至少 20 秒、保守时至少 60 秒。
//! 5. 安静了很久：主动时 40 秒、保守时 90 秒没有任何人声、文字和 AI 的声音。
//!
//! 致谢没有说到该说的词时补的那一轮排在 2 前面（「紧接着」）。空档时从上往下找第一个到了时候的开始；同一时刻只有一轮。
//! 说到一半被人打断、那个人说了话的（施工 LV-76，`cutoff.rs`）：旧的一轮作废，再开的那一轮排在旧的那一轮原来的位置（同一类
//! 的最前面；人对 AI 说话的在等着的人对 AI 说的话后面、所有文字前面），静够 `settle` 就开。
//! 第 4、5 种开始的一轮一句话都没有出，这一种的最短间隔翻倍，最多翻到 5 分钟；和它有关的一轮真的说了话以后恢复原值（施工
//! LV-73，`gap.rs`）：第 1、4 种恢复第 4 种的，第 5 种恢复第 5 种的，回文字的都不恢复；换会话两种都恢复。

use std::collections::VecDeque;

use super::ask::Waiting;
use super::cutoff::CutOff;
use super::round::{Round, slot};
use super::units::Unit;
use super::{DONE_MAX, Floor, Held, POSTS_MAX, clip, note, push_capped};
use crate::{Action, ID_MAX, Judged, Kind, Mode, Odd, Reason, Situation, Start, To, What, Why};

/// 最短间隔最多翻几次倍（再多也会被 [`crate::FloorConfig::silent_cap`] 截住）。
pub(super) const DOUBLE_MAX: u32 = 20;

/// 空档时找的先后（第 1 种不在这里：它不等空档）。主人的单位排在补谢前面（施工 LV-43）。
const ORDER: [Reason; 7] = [
    Reason::Owner,
    Reason::Thanks,
    Reason::Paid,
    Reason::Named,
    Reason::Plain,
    Reason::Unsure,
    Reason::Silence,
];

/// 一条要致谢的付费文字：回它的那一轮记着，没说到的进「要补上名字」。
#[derive(Debug, Clone)]
pub(super) struct PaidPost {
    pub(super) id: String,
    pub(super) words: Vec<String>,
}

/// 等着开始的事。
#[derive(Debug, Clone, Default)]
pub(super) struct Pending {
    /// 等这一轮播完再开始的「人对 AI 说的话」：行的编号和时间。
    addressed: VecDeque<(String, u64)>,
    /// 要补上名字的付费文字。
    pub(super) owed: VecDeque<PaidPost>,
    /// 付费的单位（含它们的后续），照交来的先后（施工 LV-36）。
    pub(super) paid: VecDeque<Unit>,
    /// 点名和普通的单位（含它们的后续），照交来的先后（施工 LV-36）。
    pub(super) texts: VecDeque<Unit>,
    /// 主人的单位，照交来的先后（施工 LV-43）。
    pub(super) owners: VecDeque<Unit>,
    /// 等着请宿主写的文字，照交来的先后（施工 LV-70）。
    pub(super) waiting: VecDeque<Waiting>,
    /// 最近一句不确定是对谁说的语音：行的编号和结束的时间。
    pub(super) unsure: Option<(String, u64)>,
    /// 被打断以后要开的一轮（施工 LV-76）。
    pub(super) cutoff: Option<CutOff>,
}

impl Pending {
    /// 有没有等着开始的「人对 AI 说的话」。
    pub(super) fn has_addressed(&self) -> bool {
        !self.addressed.is_empty()
    }

    pub(super) fn held(&self) -> Held {
        Held {
            waiting: self.waiting.len(),
            paid: self.paid.len(),
            texts: self.texts.len(),
            owners: self.owners.len(),
            addressed: self.addressed.len(),
            owed: self.owed.len(),
            cutoff: usize::from(self.cutoff.is_some()),
            ..Held::default()
        }
    }
}

impl Floor {
    /// 一句话判断完了。对 AI 说的：正在跑的一轮还没到头、并且不是文字单位或者补上名字的轮，并进它；别的有轮在跑时排着等它
    /// 播完（施工 LV-36）；没有轮就开始。
    pub(super) fn judged(&mut self, now: u64, judged: &Judged, out: &mut Vec<Action>) {
        let line = clip(&judged.line, ID_MAX);
        let end = judged.end.min(now);
        self.judged_to = self.judged_to.max(judged.end);
        // 留着的轮在等的那句话的结果（施工 LV-47）：有字，作废（施工 LV-76）。
        self.gate_judged(judged.end);
        let ai = judged.to == To::Ai;
        self.said(now, &line, judged.end, ai, out);
        match &judged.to {
            To::Ai => {
                self.hot_mark = Some(self.hot_mark.map_or(end, |mark| mark.max(end)));
                self.pending.unsure = None;
                match self.round.as_mut() {
                    Some(round) if round.merges() => {
                        round.to_person = true;
                        if round.lines.len() < DONE_MAX {
                            round.lines.push(line.clone());
                        }
                        let id = round.id;
                        out.push(Action::Merge { round: id, line });
                        note(out, What::Merge(id), Why::Running, 0);
                    }
                    Some(_) => {
                        if push_capped(&mut self.pending.addressed, (line, now), POSTS_MAX) {
                            note(out, What::Ignore, Why::Odd(Odd::TooMany), 0);
                        }
                        note(out, What::Defer, Why::Running, 0);
                    }
                    None => self.open(now, Reason::Addressed, vec![line], Vec::new(), 0, out),
                }
            }
            To::Unsure => self.pending.unsure = Some((line, end)),
            To::Post { .. } | To::Other => self.pending.unsure = None,
        }
    }

    /// 没有一轮在跑时开始下一轮：等着的第 1 种不看空档；其余的要空档，从上往下第一个到了时候的。
    pub(super) fn begin(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        if self.round.is_some() {
            return false;
        }
        if let Some((_, first)) = self.pending.addressed.front() {
            let waited = now.saturating_sub(*first);
            let lines: Vec<String> = self
                .pending
                .addressed
                .drain(..)
                .map(|(line, _)| line)
                .collect();
            self.open(now, Reason::Addressed, lines, Vec::new(), waited, out);
            return true;
        }
        if self.voice.is_some() || self.playing.is_some() {
            return false;
        }
        // 留着的轮在等打断它的那句话的结果：什么都不开（施工 LV-47）。
        if !self.gate_open(now) {
            return false;
        }
        // 人对 AI 说话的那一轮留着的：在等着的人对 AI 说的话后面、所有文字前面，人声静够了就接着说；没静够也不让文字先开。
        if let Some(index) = self.parked_index(Reason::Addressed) {
            if self.settled_at() > now {
                return false;
            }
            self.resume_parked(now, index, out);
            return true;
        }
        let cut = self.cutoff_at();
        if cut.is_some_and(|(at, place)| place == Reason::Addressed && at > now) {
            return false;
        }
        self.prune(now);
        let next = ORDER
            .into_iter()
            .find(|reason| self.ready(*reason).is_some_and(|at| at <= now));
        // 被打断以后再开的一轮（施工 LV-76）排在它占的那个位置：前面没有别的到了时候就开它。
        let rank = |reason: Reason| ORDER.iter().position(|other| *other == reason);
        if let Some((_, place)) = cut.filter(|(at, _)| *at <= now)
            && next.is_none_or(|next| rank(place) <= rank(next))
        {
            self.open(now, Reason::CutOff, Vec::new(), Vec::new(), 0, out);
            return true;
        }
        let Some(reason) = next else {
            return false;
        };
        // 先后照 `ORDER`：能请宿主写文字的时候，排在文字后面的两种让它先（施工 LV-70：那句话认得慢，两样会同时到点）。
        if matches!(reason, Reason::Unsure | Reason::Silence) && self.can_ask(now) {
            return false;
        }
        self.take(now, reason, out);
        true
    }

    /// 空档一直持续下去的话，最早什么时候会开始下一轮。
    pub(super) fn begin_due(&self) -> Option<u64> {
        if self.round.is_some() || self.voice.is_some() || self.playing.is_some() {
            return None;
        }
        if self.parked_index(Reason::Addressed).is_some() {
            return Some(self.settled_at());
        }
        let cut = self.cutoff_at();
        if let Some((at, Reason::Addressed)) = cut {
            return Some(at);
        }
        ORDER
            .into_iter()
            .filter_map(|reason| self.ready(reason))
            .chain(cut.map(|(at, _)| at))
            .min()
    }

    /// 最近一次人声结束以后静够 `settle` 的时刻；从来没有过人声的算一直静够。
    pub(super) fn settled_at(&self) -> u64 {
        self.voice_end
            .map_or(0, |end| end.saturating_add(self.config.settle))
    }

    /// 某一种最早什么时候可以开始（假定一直是空档）；没有这一种的事、或者等到那时已经不算数了是 `None`。
    fn ready(&self, reason: Reason) -> Option<u64> {
        let config = &self.config;
        let hot_end = self.hot_end();
        let hush = self.hush_until.unwrap_or(0);
        let interval = slot(reason).map_or(0, |slot| self.interval(slot));
        // 由文字引起的轮：最近一次人声结束以后要静够 `settle`；从来没有过人声的算静够。
        let settled = self.settled_at();
        // 这一类留着的轮（施工 LV-47）是队头：它那一类的条件照旧，「报好」的时刻算它留下的时刻。
        let parked = self.parked_as(reason).map(|round| round.activity);
        // 自己开口的两种关着（施工 LV-55）：不开始；留着的（被打断、被让开的）照旧能接着说。
        if self.reserved && parked.is_none() && matches!(reason, Reason::Unsure | Reason::Silence) {
            return None;
        }
        // 被打断以后要再开的一轮排在它那一类的最前面（施工 LV-76）：排着的、自己开口的都等它。
        if parked.is_none() && self.behind_cutoff(reason) {
            return None;
        }
        let class_parked = self.parked_index(reason).is_some();
        // 请了宿主写、还没说的那个单位先说（施工 LV-70）：别的文字单位（[`Pending::head`]）、自己开口的两种等它。
        if matches!(reason, Reason::Unsure | Reason::Silence) && self.pending.asked().is_some() {
            return None;
        }
        match reason {
            // 主人的单位：队头好了就开，不等人声静够、聊得正热、「让它停」以后那段时间（它就是主人的话，施工 LV-43）。
            Reason::Owner if parked.is_some() => Some(0),
            Reason::Owner => self.pending.owners.front()?.ready.map(|_| 0),
            Reason::Thanks => {
                (parked.is_some() || !self.pending.owed.is_empty()).then_some(settled)
            }
            Reason::Paid => {
                // 队头没好就等，不越过它（施工 LV-36）；聊得正热最多等到报好以后 `paid_wait`。
                let ready = match parked {
                    Some(at) => at,
                    None => self.pending.paid.get(self.pending.head(reason)?)?.ready?,
                };
                let waited = hot_end.min(ready.saturating_add(config.paid_wait));
                Some(waited.max(settled))
            }
            Reason::Named => {
                if parked.is_none() {
                    // 同一类留着的是普通的：它是队头，点名的不越过它。
                    if class_parked {
                        return None;
                    }
                    let head = self.pending.texts.get(self.pending.head(reason)?)?;
                    head.ready?;
                    if !matches!(head.kind, Kind::Named) {
                        return None;
                    }
                }
                Some(hot_end.max(settled))
            }
            Reason::Plain => {
                if parked.is_none() {
                    if class_parked {
                        return None;
                    }
                    let head = self.pending.texts.get(self.pending.head(reason)?)?;
                    head.ready?;
                    if !matches!(head.kind, Kind::Plain) {
                        return None;
                    }
                }
                Some(self.plain_from())
            }
            Reason::Unsure => {
                let (_, end) = self.pending.unsure.as_ref()?;
                let voice_end = self.voice_end.unwrap_or(0).max(*end);
                let last = self
                    .unsure_start
                    .map_or(0, |at| at.saturating_add(interval));
                let at = voice_end
                    .saturating_add(config.unsure_after)
                    .max(last)
                    .max(hush);
                (at <= end.saturating_add(config.unsure_keep)).then_some(at)
            }
            Reason::Silence => {
                let last = [
                    self.born,
                    self.voice_end,
                    self.last_text,
                    self.ai_end.map(|ai| ai.at),
                    self.kind_end[1],
                ]
                .into_iter()
                .flatten()
                .max()?;
                Some(last.saturating_add(interval).max(hush))
            }
            Reason::Addressed | Reason::CutOff => None,
        }
    }

    /// 普通的文字最早什么时候可以开（假定一直是空档、宿主报好了）；请宿主写普通的也照它（施工 LV-70）：不在聊得正热、离 AI 上次
    /// 说完过了 `plain_after`（场景给的，施工 LV-17；AI 还没说过话时不用等）、不在「让它停」以后那段时间里、人声静够。
    pub(super) fn plain_from(&self) -> u64 {
        let plain_after = self.plain_after.unwrap_or(self.config.plain_after);
        let after = self
            .ai_end
            .map_or(0, |ai| ai.at.saturating_add(plain_after));
        self.hot_end()
            .max(after)
            .max(self.hush_until.unwrap_or(0))
            .max(self.settled_at())
    }

    /// 不确定、安静了很久现在的最短间隔（翻过倍的，最多 [`crate::FloorConfig::silent_cap`]）。
    pub(super) fn interval(&self, slot: usize) -> u64 {
        let config = &self.config;
        let cautious = self.mode == Mode::Cautious;
        let base = match slot {
            0 if cautious => config.unsure_every_cautious,
            0 => config.unsure_every,
            _ if cautious => config.silence_cautious,
            _ => config.silence,
        };
        let times = self.doubled.get(slot).copied().unwrap_or(0).min(DOUBLE_MAX);
        base.saturating_mul(1_u64 << times)
            .min(config.silent_cap.max(base))
    }

    /// 丢掉过了时候的：太久以前的不确定的语音。文字单位不过期（施工 LV-36）。
    fn prune(&mut self, now: u64) {
        let unsure_keep = self.config.unsure_keep;
        if self
            .pending
            .unsure
            .as_ref()
            .is_some_and(|(_, end)| end.saturating_add(unsure_keep) < now)
        {
            self.pending.unsure = None;
        }
    }

    /// 拿出这一种等着的事，开始一轮；这一类有留着的轮的，接着说它（施工 LV-47）。
    fn take(&mut self, now: u64, reason: Reason, out: &mut Vec<Action>) {
        if let Some(index) = self.parked_index(reason) {
            self.resume_parked(now, index, out);
            return;
        }
        let pending = &mut self.pending;
        let head = pending.head(reason).unwrap_or(0);
        let mut asked = Vec::new();
        let (lines, owed, first): (Vec<String>, Vec<PaidPost>, Option<u64>) = match reason {
            Reason::Thanks => {
                let posts: Vec<PaidPost> = pending.owed.drain(..).collect();
                let lines = posts.iter().map(|post| post.id.clone()).collect();
                (lines, Vec::new(), None)
            }
            // 一个单位一轮（施工 LV-36）：只拿队头（有请了的是请了的那个，施工 LV-70）。付费单位自己那一轮查致谢；后续建的
            // 时候就没留词，查了也一定算说到。
            Reason::Paid => match pending.paid.remove(head) {
                Some(unit) => {
                    let lines = unit.lines();
                    let owed = match unit.kind {
                        Kind::Paid { words } => vec![PaidPost { id: unit.id, words }],
                        _ => Vec::new(),
                    };
                    (lines, owed, unit.ready)
                }
                None => (Vec::new(), Vec::new(), None),
            },
            Reason::Owner => match pending.owners.pop_front() {
                Some(unit) => (unit.lines(), Vec::new(), unit.ready),
                None => (Vec::new(), Vec::new(), None),
            },
            Reason::Named | Reason::Plain => match pending.texts.remove(head) {
                Some(unit) => {
                    let lines = unit.lines();
                    asked = unit.asked;
                    (lines, Vec::new(), unit.ready)
                }
                None => (Vec::new(), Vec::new(), None),
            },
            Reason::Unsure => match pending.unsure.take() {
                Some((line, end)) => (vec![line], Vec::new(), Some(end)),
                None => (Vec::new(), Vec::new(), None),
            },
            Reason::Silence | Reason::Addressed | Reason::CutOff => (Vec::new(), Vec::new(), None),
        };
        let waited = first.map_or(0, |first| now.saturating_sub(first));
        self.open(now, reason, lines, owed, waited, out);
        if let Some(round) = self.round.as_mut() {
            // 播出第一句以前有人说话要收回的（施工 LV-70）。
            round.asked = asked;
        }
    }

    /// 开始一轮：编号加一，带着原因、回的行、当前情况交出去，记一笔。被打断以后再开的（施工 LV-76）回的行、占的位置照记下的
    /// 那一份。
    pub(super) fn open(
        &mut self,
        now: u64,
        reason: Reason,
        mut lines: Vec<String>,
        owed: Vec<PaidPost>,
        mut waited: u64,
        out: &mut Vec<Action>,
    ) {
        self.rounds += 1;
        let id = self.rounds;
        let cut = match reason {
            Reason::CutOff => self.pending.cutoff.take(),
            _ => None,
        };
        let situation = self.situation(now);
        if reason == Reason::Unsure {
            self.unsure_start = Some(now);
        }
        if let Some(cut) = &cut {
            lines.clone_from(&cut.lines);
            waited = now.saturating_sub(cut.since);
            // 这几行由它回，不再另开「不确定」。
            self.pending
                .unsure
                .take_if(|(line, _)| cut.lines.contains(line));
        }
        let mut round = Round::new(id, reason, lines.clone(), now, owed);
        if let Some(cut) = &cut {
            (round.place, round.cuts) = (cut.place, cut.times);
        }
        self.round = Some(round);
        self.wait = None;
        out.push(Action::Start(Start {
            round: id,
            reason,
            lines,
            cut: cut.map(|cut| cut.round),
            situation,
        }));
        note(out, What::Start(id), Why::Rule(reason), waited);
    }

    /// 当前情况。
    fn situation(&self, now: u64) -> Situation {
        Situation {
            mode: self.mode,
            hot: now < self.hot_end(),
            previous: self.previous,
            // 换过会话的，安静的时长从切换的时刻和那个时刻里晚的算起（施工 LV-11）。
            since_ai: self
                .ai_end
                .map(|ai| now.saturating_sub(ai.at.max(self.switched_at.unwrap_or(0)))),
            since_voice: if self.voice.is_some() {
                Some(0)
            } else {
                self.voice_end
                    .map(|end| now.saturating_sub(end.max(self.switched_at.unwrap_or(0))))
            },
            waiting: self.pending.paid.len()
                + self.pending.texts.len()
                + self.pending.owners.len()
                + self.pending.waiting.len(),
            quiet: self.silent_for(now),
        }
    }

    /// 安静了多久：离人声结束、AI 的声音结束、上一条文字、起来或者换会话（`born`）里最晚的那个（施工 LV-11）。
    fn silent_for(&self, now: u64) -> u64 {
        if self.voice.is_some() || self.playing.is_some() {
            return 0;
        }
        [
            self.born,
            self.voice_end,
            self.ai_end.map(|ai| ai.at),
            self.last_text,
        ]
        .into_iter()
        .flatten()
        .max()
        .map_or(0, |last| now.saturating_sub(last))
    }
}

#[cfg(test)]
mod tests;
