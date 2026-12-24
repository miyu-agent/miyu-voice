//! 人一开口就停（施工 LV-62）。
//!
//! 有人开口时 AI 正在播这一轮的一句，这一轮的原因能留着（文字单位、补上名字、人对 AI 说话），并且这一句剩下的不少于
//! `nearly_done`（500 毫秒）：开口的那一刻交 [`Action::Hold`]，这一句整句放回这一轮排着的句子的最前面，不压低；这一轮还是
//! 正在跑的一轮。之后分两种：
//!
//! - 这一次人声攒够 `cut_after`：这一轮留着（`park.rs`），那一句已经停了，不再停。
//! - 人声结束时没攒够（短的一声）：这一轮不留着、不作废，人声结束以后过 `after_short`（300 毫秒）从这一句的开头接着播，
//!   走「播这一句」唯一的出口（`gap.rs`）。其间又有人开口的，重新照这两种算。
//!
//! 同一句因为短的一声重播过一次以后，再播它的时候有人开口不再马上停：照老办法压低，攒够 `cut_after` 才停下、留着。留着以后
//! 接着说的不受这一条管。
//!
//! 剩下不到 `nearly_done` 的（让它播完）、原因不能留着的（不确定、安静了很久）、AI 没有在播的，开口时照旧（`voice.rs`）。

use super::Floor;
use super::park::{hold, parkable};
use crate::{Action, Why};

/// 人一开口就停下的那一句。
#[derive(Debug, Clone, Copy)]
pub(super) struct Stopped {
    /// 哪一轮。
    pub(super) round: u64,
    /// 哪一句。
    pub(super) id: u64,
    /// 因为短的一声重播过了：再播它的时候有人开口只压低。
    pub(super) replayed: bool,
}

impl Floor {
    /// 有人开口了：照模块说明该停就停下这一句，交回停了没有。
    pub(super) fn stop_at_onset(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        let (Some(round), Some(playing)) = (self.round.as_mut(), self.playing.as_ref()) else {
            return false;
        };
        if playing.round != round.id || playing.finishing || !parkable(round.reason) {
            return false;
        }
        let id = playing.id;
        if self
            .stopped
            .is_some_and(|stopped| stopped.replayed && stopped.id == id)
        {
            return false;
        }
        let started = playing.started.unwrap_or(playing.emitted);
        let played = now.saturating_sub(started).min(playing.duration);
        if playing.duration - played < self.config.nearly_done {
            return false;
        }
        let Some(playing) = self.playing.take() else {
            return false;
        };
        self.ai_end = Some(hold(now, playing, round, Why::Onset, 0, out));
        self.stopped = Some(Stopped {
            round: round.id,
            id,
            replayed: false,
        });
        true
    }

    /// 开口时停下的那一句还没定是不是短的一声：它那一轮还是正在跑的一轮、没有扣着（施工 LV-83），还没重播。
    pub(super) fn holding(&self) -> Option<Stopped> {
        self.stopped.filter(|stopped| {
            !stopped.replayed
                && self
                    .round
                    .as_ref()
                    .is_some_and(|round| round.id == stopped.round && round.waits.is_none())
        })
    }

    /// 短的一声以后重播那一句的时刻：人声结束以后过 `after_short`。没有人在说、那一句还排在最前面才有。
    pub(super) fn replay_at(&self) -> Option<u64> {
        if self.voice.is_some() {
            return None;
        }
        let stopped = self.holding()?;
        let head = self.round.as_ref()?.queue.front()?;
        if head.id != stopped.id {
            return None;
        }
        Some(
            self.voice_end
                .unwrap_or(0)
                .saturating_add(self.config.after_short),
        )
    }

    /// 播出去的是开口时停下的那一句：记下它因为短的一声重播过了。
    pub(super) fn replayed(&mut self, id: u64) {
        if let Some(stopped) = self.stopped.as_mut()
            && stopped.id == id
        {
            stopped.replayed = true;
        }
    }
}

#[cfg(test)]
mod tests;
