//! 人声停了一下、又接着说（施工 LV-6）：照 [`Vad::voiced`] 在报过开口的区间里报 [`Event::Pause`]、[`Event::Resume`]。
//!
//! 先后保证（见 [`Event`]）：开口以后停顿和接着说交替，可以停在停顿上，最后是结束；报开口的那一刻已经停着的，紧跟着报一个
//! 停顿。`at` 扣掉检测的滞后（[`Vad::pause_lag`]、[`Vad::resume_lead`]），夹在「这个区间里上一个事件的 `at`」和眼下的
//! 位置之间，所以位置不倒退。

use super::Hearer;
use crate::tally::as_u64;
use crate::{Embedder, Event, Vad};

/// 一个人声区间里停一下、接着说的记账（区间开始时重建）。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Pausing {
    /// 检测器眼下报的是不是有人声。
    voiced: bool,
    /// 眼下这个状态（有、没有）从哪个采样位置起（扣掉了滞后）。
    since: u64,
    /// 交出去的最后一个是不是停顿。
    paused: bool,
    /// 这个区间里交出去的最后一个事件（开口、停顿、接着说）的位置。
    last: u64,
}

impl Pausing {
    /// 区间从 `start` 开始，检测器这时报的是 `voiced`。
    pub(super) fn new(start: u64, voiced: bool) -> Pausing {
        Pausing {
            voiced,
            since: start,
            paused: false,
            last: start,
        }
    }

    /// 这个区间里交出去的最后一个事件的位置。
    pub(super) fn last(&self) -> u64 {
        self.last
    }
}

impl<V: Vad, E: Embedder> Hearer<V, E> {
    /// 刚交了 `length` 个采样：检测器报的有没有人声变了的，记下变的地方（扣掉滞后）。
    pub(super) fn track_voiced(&mut self, length: u64) {
        let voiced = self.vad.voiced();
        if voiced == self.pausing.voiced {
            return;
        }
        let back = if voiced {
            self.vad.resume_lead()
        } else {
            self.vad.pause_lag()
        };
        self.pausing.voiced = voiced;
        self.pausing.since = (self.position - length).saturating_sub(as_u64(back));
    }

    /// 报过开口的区间里，交出去的和检测器眼下报的对不上：报停顿或者接着说。
    pub(super) fn report_pause(&mut self, events: &mut Vec<Event>) {
        if !self.talk.as_ref().is_some_and(|talk| talk.told) {
            return;
        }
        let pausing = &mut self.pausing;
        if pausing.paused != pausing.voiced {
            return;
        }
        let at = pausing.since.max(pausing.last).min(self.position);
        events.push(if pausing.voiced {
            Event::Resume { at }
        } else {
            Event::Pause { at }
        });
        pausing.paused = !pausing.voiced;
        pausing.last = at;
    }
}

#[cfg(test)]
mod tests;
