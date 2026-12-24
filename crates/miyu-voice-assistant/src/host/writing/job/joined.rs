//! 正在调工具的时候人又说了一句，并了进去（施工 LV-83）：工具不停。以前就写好、还没出声的先留着（场控开了轮的由场控扣着，没开轮
//! 的撤回来），听过这一句又写了新的，新的一报好以前的就不要；选择不说、出错、一直没有再写的，照旧念以前的。
//!
//! 哪些字听过它：并进来的时候没有请求在路上的（工具在跑），是下一次请求写的；有的（工具回来了、正在写），是那一次写完以后
//! 的。核心那一轮刚好结束、为这一句另开了一轮的，是那一轮的。接连并进来几句的，以最后一句为准。
//!
//! 已经出声的一轮并进来的只记着等核心那一轮，写的照旧接着念。

use voice_engine::Thought;
use voice_floor::Reason;

use super::close::report;
use super::{Job, Model, Origin, Play, Tools, Write};
use crate::host::writing::Do;

/// 听过那一句的请求最多等多久还没有开：10 秒。
const WAIT: u64 = 10_000;

/// 并进来一句，以前写的怎么办。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::host::writing) enum Before {
    /// 照旧接着念。
    GoOn,
    /// 留着等着换；场控扣着的是哪一轮（有的话）。
    Wait(Option<u64>),
}

/// 并进来了一句，还没有下文。
#[derive(Debug, Clone)]
pub(super) struct Joined {
    /// 并进来的几行在主线里的序号。
    lines: Vec<u64>,
    /// `turn.joined` 的序号。
    seq: Option<u64>,
    /// 从这以后写的字听过它。
    fresh: bool,
    /// 核心那一轮在它并进去以前就结束了：等另开的一轮。
    over: bool,
    /// 从什么时候起等听过它的那一次请求。
    since: u64,
    /// 在路上的那一次请求听过并进来的头几句。
    known: u32,
    /// 以前写的留着、听过它写的报好了就换：场控扣着的几轮，各听过头几句。没有的照旧接着念。
    swap: Option<Vec<(u64, u32)>>,
    /// 朗读工具交来的语音是以前写的。
    voice_old: bool,
}

impl Joined {
    /// 接着写的听过头几句；一共并进来了 `joins` 句。
    fn heard(&self, joins: u32) -> u32 {
        if self.fresh { joins } else { self.known }
    }
}

impl Job {
    /// 人用语音说话开的一件（被打断以后再开的、不确定是不是对它说的也算）。
    pub(in crate::host::writing) fn voiced(&self) -> bool {
        matches!(
            self.origin,
            Origin::Floor {
                reason: Reason::Addressed | Reason::CutOff | Reason::Unsure,
                ..
            }
        )
    }

    /// 在做事，不能停：在调工具，或者调过了、在接着写。
    pub(in crate::host::writing) fn at_work(&self) -> bool {
        self.write == Write::Running
            && !self.cut
            && (self.tools != Tools::Idle || self.yielded.is_some())
    }

    /// 并进来了一句。
    pub(in crate::host::writing) fn join_in(
        &mut self,
        now: u64,
        lines: Vec<u64>,
        before: Before,
        out: &mut Vec<Do>,
    ) {
        let last = self.joined.take();
        let known = last
            .as_ref()
            .map_or(self.joins, |joined| joined.heard(self.joins));
        let mut swap = last.and_then(|joined| joined.swap);
        if let Before::Wait(hold) = before {
            let holds = swap.get_or_insert_default();
            holds.retain(|(round, _)| Some(*round) != hold);
            holds.extend(hold.map(|round| (round, known)));
        }
        if swap.is_some() {
            self.joins += 1;
            self.recall_reported(out);
        }
        self.joined = Some(Joined {
            lines,
            seq: None,
            fresh: false,
            over: false,
            since: now,
            known,
            swap,
            voice_old: true,
        });
    }

    /// 报好了、场控还没开轮的几段撤回来。
    fn recall_reported(&mut self, out: &mut Vec<Do>) {
        for seg in &mut self.segments {
            if seg.play == Play::Reported {
                out.push(Do::Withdraw { id: seg.id.clone() });
                seg.play = Play::Held;
            }
        }
    }

    /// 听过头几句的才不用等着换；没有在等的是 0。
    pub(super) fn latest(&self) -> u32 {
        let waits = |joined: &&Joined| joined.swap.is_some();
        self.joined.as_ref().filter(waits).map_or(0, |_| self.joins)
    }

    /// 核心记下并进来了（`turn.joined`，序号 `seq`）：没有请求在路上的，下一次请求就听到了。
    pub(in crate::host::writing) fn turn_joined(&mut self, now: u64, seq: u64, lines: &[u64]) {
        let asking = self.model == Model::Asked;
        if let Some(joined) = self.waiting_for(lines) {
            joined.seq = Some(seq);
            (joined.fresh, joined.since) = (!asking, now);
        }
    }

    /// 一次请求开始了：核心开了轮（`lines` 是开它的几条），或者工具回来了接着问。
    pub(in crate::host::writing) fn request(&mut self, lines: &[u64]) {
        self.model = Model::Asked;
        if let Some(joined) = self.waiting_for(lines) {
            (joined.fresh, joined.over) = (true, false);
        }
    }

    /// 一次请求写完了；它看到了序号 `seen` 为止的。
    pub(in crate::host::writing) fn answered(&mut self, now: u64, seen: u64, out: &mut Vec<Do>) {
        self.model = Model::Idle;
        let Some(joined) = self.joined.as_mut() else {
            return;
        };
        joined.voice_old = !joined.fresh;
        if joined.fresh {
            return;
        }
        match joined.seq {
            // 这一次自己就听到了。
            Some(seq) if seen >= seq => self.settle_joined(out),
            Some(_) => (joined.fresh, joined.since) = (true, now),
            None => joined.since = now,
        }
    }

    /// `seqs` 里有并进来的那几行，或者记下它们并进来的那一条（核心为它们另开的一轮带的是它）。
    fn waiting_for(&mut self, seqs: &[u64]) -> Option<&mut Joined> {
        self.joined.as_mut().filter(|joined| {
            let known = joined.lines.iter().chain(&joined.seq);
            known.into_iter().any(|seq| seqs.contains(seq))
        })
    }

    /// 要写新的一截了：听过那一句的写进新的一段，以前的一段到此为止。交回要写的听过头几句。`voice` 是朗读工具的语音。
    pub(super) fn turn_page(&mut self, voice: bool, out: &mut Vec<Do>) -> u32 {
        let latest = self.latest();
        let Some(joined) = self.joined.as_ref().filter(|_| latest > 0) else {
            return self.joins;
        };
        if !joined.fresh || voice && joined.voice_old {
            return joined.known;
        }
        let holds = joined.swap.iter().flatten();
        if let Some(seg) = self.segments.last_mut().filter(|seg| !seg.closed) {
            match seg.play {
                Play::Bound(round) if holds.into_iter().any(|(of, _)| *of == round) => {
                    seg.closed = true;
                    out.push(Do::Think(Thought::Ended { round }));
                }
                Play::Held if seg.heard < latest => seg.closed = true,
                _ => {}
            }
        }
        latest
    }

    /// 最后一段有一句念得出来了：报好；听过并进来的那一句的，以前写的这时不要了。以前写的只记着，等换不换。
    pub(super) fn speakable(&mut self, out: &mut Vec<Do>) {
        let latest = self.latest();
        let Some(seg) = self.segments.last_mut() else {
            return;
        };
        seg.ready = true;
        if seg.heard < latest {
            return;
        }
        if latest > 0 {
            self.keep(latest, out);
        }
        let class = self.class;
        if let Some(seg) = self.segments.last_mut() {
            self.reported |= report(seg, class, out);
        }
    }

    /// 有下文了：听过头 `least` 句的留着，别的不要了。场控扣着的告诉它；没开轮的，留着的报好，不要的记「没说出来」。
    fn keep(&mut self, least: u32, out: &mut Vec<Do>) {
        let latest = self.latest();
        let Some(joined) = self.joined.take() else {
            return;
        };
        for (round, heard) in joined.swap.into_iter().flatten() {
            let keep = heard >= least;
            out.push(Do::Think(Thought::Revised { round, keep }));
        }
        let (class, failed) = (self.class, matches!(self.write, Write::Failed(_)));
        for seg in &mut self.segments {
            if seg.play != Play::Held || seg.heard >= latest {
                continue;
            }
            if seg.ready && seg.heard >= least && !failed {
                self.reported |= report(seg, class, out);
            } else {
                self.lost.extend(seg.give_up());
            }
        }
    }

    /// 不会再有听过它的字了（核心那一轮结束了、收住了，或者写以前的那一次自己就听到了）：照旧念以前写的；连着并进来几句的，
    /// 只念离现在最近的那一批。
    pub(super) fn settle_joined(&mut self, out: &mut Vec<Do>) {
        let holds = self.joined.iter().flat_map(|joined| &joined.swap).flatten();
        let ready = |seg: &&super::Segment| seg.play == Play::Held && seg.ready;
        let segments = self.segments.iter().filter(ready).map(|seg| seg.heard);
        let least = holds.map(|(_, heard)| *heard).chain(segments).max();
        self.keep(least.unwrap_or(0), out);
    }

    /// 核心那一轮结束了，可是那一句还没有并进去：核心会为它另开一轮，等着，先不算结束。
    pub(super) fn wait_for_next(&mut self) -> bool {
        let Some(joined) = self.joined.as_mut() else {
            return false;
        };
        joined.over = joined.seq.is_none() && !joined.fresh;
        joined.over
    }

    /// 核心那一轮结束了（认轮还在等接着的一轮）。
    pub(in crate::host::writing) fn turn_over(&mut self, now: u64) {
        self.model = Model::Idle;
        if let Some(joined) = self.joined.as_mut() {
            (joined.over, joined.since) = (true, now);
        }
    }

    /// 听过那一句的一轮很久都没有开、不会开了。
    pub(in crate::host::writing) fn join_lost(&self, now: u64) -> bool {
        self.joined
            .as_ref()
            .is_some_and(|joined| joined.over && now.saturating_sub(joined.since) >= WAIT)
    }

    /// 核心不收那一句：当它没有并进来。那一轮已经结束了的交回 `true`。
    pub(in crate::host::writing) fn join_refused(&mut self, out: &mut Vec<Do>) -> bool {
        let over = self.joined.as_ref().is_some_and(|joined| joined.over);
        self.settle_joined(out);
        over
    }

    /// 人又说了一句、为它另开一轮（施工 LV-83）：写完了、场控还没开轮的几段没有听过它，撤掉，记「没说出来」。
    pub(in crate::host::writing) fn outdated(&mut self, out: &mut Vec<Do>) {
        self.recall_reported(out);
        for seg in &mut self.segments {
            if seg.play == Play::Held {
                self.lost.extend(seg.give_up());
            }
        }
    }
}
