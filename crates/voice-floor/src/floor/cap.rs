//! 一轮最多说多久（施工 LV-23、LV-25）：换会话时给的 `speak_max`（[`crate::Event::Switch`]）。
//!
//! 一句播完（或者停了、当作播完了）、还没交出下一句的时候看，两条里有一条成立，这一轮到此为止：
//!
//! - 这一轮播出去的声音加起来（`Round::spoken`）不短于它，并且还有没播的（排着的，或者后端还没说结束）（施工 LV-23）；
//! - 这一轮已经完整播过至少一句，排在最前面的那一句的时长加上已经播出去的严格大于它：会说超的那一句不开始（施工 LV-25）。
//!
//! 头一句不管多长都播（一轮至少说一句）。落闸时先交 [`crate::Action::Capped`]（带落闸时已经播出去的，按第二条落的可能小于
//! `speak_max`），再走打断的那条路（[`crate::Action::Interrupt`]，原因 [`crate::Why::Capped`]）：排着的句子不播，交给后端的
//! 那一头告诉头脑没说出来。这时没有在播的句子，所以不会在一句中间切；只有一句、这一句本身就超过这个数的，播完这一句为止。
//!
//! - 收尾照「被打断」（`Closing::Cut`）：说了话，不算「它选择不说」，间隔不翻倍；这一轮欠的致谢照完整播完的句子判断（没说到
//!   名字的照旧补谢，补谢的那一轮也受这道闸管）。和收住（施工 LV-19）不同，欠的致谢不清掉。
//! - 主人直接对 AI 说的轮（[`crate::Event::Direct`]，含并进的）不设这道闸。
//! - 后端已经说了结束、排着的也播完了的，照常收尾，不算被闸住。

use super::Floor;
use super::round::Ending;
use super::voice::Cause;
use crate::Action;

impl Floor {
    /// 这一轮是主人直接对 AI 说的：不设闸。不属于正在跑的那一轮的只记一笔。
    pub(super) fn direct(&mut self, id: u64, out: &mut Vec<Action>) {
        match self.round.as_mut().filter(|round| round.id == id) {
            Some(round) => round.direct = true,
            None => self.not_this_round(id, out),
        }
    }

    /// 没有在播的句子、不是主人直接说的轮，并且这一轮说够了、还有没播的，或者完整播过一句以后排在最前面的那一句播了会超：
    /// 收住这一轮，交回 `true`。
    pub(super) fn cap(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        let Some(max) = self.speak_max.filter(|max| *max > 0) else {
            return false;
        };
        if self.playing.is_some() {
            return false;
        }
        let Some(round) = self.round.as_ref() else {
            return false;
        };
        if round.direct {
            return false;
        }
        let left = !round.queue.is_empty() || round.ending == Ending::No;
        let full = round.spoken >= max && left;
        // 施工 LV-25：头一句不管多长都播，所以要已经完整播过一句。
        let over = !round.done.is_empty()
            && round
                .queue
                .front()
                .is_some_and(|head| round.spoken.saturating_add(head.duration) > max);
        if !full && !over {
            return false;
        }
        out.push(Action::Capped {
            round: round.id,
            spoken: round.spoken,
        });
        self.cut_off(now, Cause::Cap, out);
        true
    }
}

#[cfg(test)]
mod tests;
