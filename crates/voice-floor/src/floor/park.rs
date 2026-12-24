//! 被人声打断的轮留着，等打断它的那句话的结果（施工 LV-47）；那句话有字就作废（施工 LV-76，`cutoff.rs`），没有字才接着说。
//!
//! 人声攒够 `cut_after` 时正在说的一轮，原因是文字单位（付费、点名、普通、主人）、补上名字、人对 AI 说话的，不作废：
//! 正在播的那一句剩下不到 500 毫秒的让它播完，别的交 [`Action::Hold`]（停下但留着，整句放回排着的句子的最前面），这一轮
//! 挪进留着的轮（[`Action::Park`]），不交「打断这一轮」。留着的轮一类最多一个，算它那一类队的队头（人对 AI 说话的那一类在
//! 「等着的人对 AI 说的话」后面、所有文字前面）。
//!
//! 接着说（[`Action::Resume`]）要两样：人声结束以后过了 `resume_wait` 还没有结果（当成没有字的一声），等的时候不开别的轮；
//! 再照它那一类平常开一轮的条件。收到一个结束不早于那一次人声开口的判断就是有字，作废。留着的轮后端说结束了、排着的也空了，
//! 就地按正常结束收尾。「让它停」、换会话、收住、打开「对它说」（施工 LV-69）、普通的和点名的留着超过 `park_keep`（施工
//! LV-70）时也作废。作废都交「打断这一轮」，听到了哪里是完整播完的那几句，加上停下的那一句播到的地方（施工 LV-76）。
//!
//! 施工 LV-62 起正在播的那一句多半在人开口时已经停下、放回去了（`onset.rs`）：攒够 `cut_after` 时这里只留着这一轮，不再停。

use super::round::{Closing, Ending, Queued, Round};
use super::{AiEnd, Floor, Playing, note};
use crate::{Action, FloorConfig, Previous, Reason, What, Why};

/// 在等打断它的那句话的结果。
#[derive(Debug, Clone, Copy)]
pub(super) struct Gate {
    /// 那一次人声开口的时刻：结束不早于它的判断算那句话的结果。
    pub(super) onset: u64,
    /// 结果到了。
    pub(super) known: bool,
}

/// 被人声打断时留着的原因：文字单位、补上名字、人对 AI 说话。安静了很久、不确定的照旧作废。
pub(super) fn parkable(reason: Reason) -> bool {
    matches!(
        reason,
        Reason::Paid
            | Reason::Named
            | Reason::Plain
            | Reason::Owner
            | Reason::Thanks
            | Reason::Addressed
            | Reason::CutOff
    )
}

/// 留着的轮占哪一类（一类最多一个）：点名和普通同一类。被打断以后再开的照它占的位置（[`Round::place`]）问。
pub(super) fn class(reason: Reason) -> u8 {
    match reason {
        Reason::Paid => 0,
        Reason::Named | Reason::Plain => 1,
        Reason::Owner => 2,
        Reason::Thanks => 3,
        Reason::Addressed => 4,
        Reason::Unsure | Reason::Silence | Reason::CutOff => 5,
    }
}

/// 留得太久要作废的：普通的、点名的（施工 LV-70）；还没出过声的不算（施工 LV-76：没有旧话可重说，作废了那几条就没有回）。
fn expires(round: &Round) -> bool {
    round.sounded.is_some() && matches!(round.place, Reason::Named | Reason::Plain)
}

/// 留到什么时候作废。调工具的时候扣着的（施工 LV-83）由后端说还要不要，多半比 `park_keep` 久；另有一个长得多的期限，只防事
/// 情在路上丢了。
fn expiry(round: &Round, config: &FloorConfig) -> Option<u64> {
    let keep = if round.waits.is_some() {
        config.merge_keep
    } else if expires(round) {
        config.park_keep
    } else {
        return None;
    };
    Some(round.parked_at.saturating_add(keep))
}

/// 停下正在播的这一句、留着（施工 LV-47、LV-62）：交 [`Action::Hold`]、记一笔，这一句整句放回 `round` 排着的句子的最前面，
/// 播了的算进这一轮说了多久。交回 AI 的声音停在哪里。
pub(super) fn hold(
    now: u64,
    playing: Playing,
    round: &mut Round,
    why: Why,
    waited: u64,
    out: &mut Vec<Action>,
) -> AiEnd {
    let started = playing.started.unwrap_or(playing.emitted);
    let played = now.saturating_sub(started).min(playing.duration);
    out.push(Action::Hold { id: playing.id });
    note(out, What::Hold(playing.id), why, waited);
    round.spoken = round.spoken.saturating_add(played);
    round.held = Some((playing.id, played));
    round.queue.push_front(Queued {
        id: playing.id,
        text: playing.text,
        duration: playing.duration,
        since: now,
        before_tool: false,
    });
    AiEnd {
        at: now,
        round: round.id,
        spoken: round.spoken,
    }
}

impl Floor {
    /// 人声打断正在跑的这一轮：留着（见模块说明）。`heard` 是这一次人声攒了多少，`onset` 是它开口的时刻。
    pub(super) fn park(&mut self, now: u64, heard: u64, onset: u64, out: &mut Vec<Action>) {
        let Some(mut round) = self.round.take() else {
            return;
        };
        let nearly_done = self.config.nearly_done;
        if let Some(playing) = self
            .playing
            .as_mut()
            .filter(|playing| playing.round == round.id)
        {
            // 播到这时还没报开始播的（播放那一头漏报）：当它出过声。
            round.sounded.get_or_insert(now);
            let started = playing.started.unwrap_or(playing.emitted);
            let played = now.saturating_sub(started).min(playing.duration);
            if playing.duration - played < nearly_done {
                // 快播完了：让它播完（播完时照编号找到留着的这一轮，记成完整播完）。
                if !playing.finishing {
                    playing.finishing = true;
                    note(out, What::LetFinish(playing.id), Why::Persisted, heard);
                }
            } else if let Some(playing) = self.playing.take() {
                self.ai_end = Some(hold(now, playing, &mut round, Why::Persisted, heard, out));
            }
        }
        // 开口时停下的那一句（施工 LV-62）跟着这一轮留着；之后再播它不再受「只因为短的一声重来一次」管。
        self.stopped = None;
        round.activity = now;
        round.parked_at = now;
        let id = round.id;
        if self.resumed == Some(id) {
            self.resumed = None;
        }
        // 同一类已经有留着的（照规则不会有）：旧的作废，不让它悄悄留着。
        if let Some(index) = self
            .parked
            .iter()
            .position(|old| old.waits.is_none() && class(old.place) == class(round.place))
        {
            let old = self.parked.remove(index);
            self.discard(now, &old, Why::Persisted, out);
        }
        self.parked.push(round);
        self.gate = Some(Gate {
            onset,
            known: false,
        });
        self.previous = Previous::Interrupted;
        self.wait = None;
        out.push(Action::Park { round: id });
        note(out, What::Park(id), Why::Persisted, heard);
        // 同一次人声前面的半句可能已经认出来了（施工 LV-76）。
        self.cut_result(now, None, out);
    }

    /// 作废留着的轮：`which` 是 `None` 的全部（「让它停」、换会话、打开「对它说」），`Some` 的只那一轮（收住）。交回作废了
    /// 几轮。
    pub(super) fn drop_parked(
        &mut self,
        now: u64,
        which: Option<u64>,
        why: Why,
        out: &mut Vec<Action>,
    ) -> usize {
        let (gone, kept): (Vec<Round>, Vec<Round>) = std::mem::take(&mut self.parked)
            .into_iter()
            .partition(|round| which.is_none_or(|id| round.id == id));
        self.parked = kept;
        let count = gone.len();
        for round in &gone {
            self.discard(now, round, why, out);
        }
        if self.parked.is_empty() {
            self.gate = None;
        }
        count
    }

    /// 普通的、点名的一轮（含后续）留着超过 `park_keep` 还没轮到接着说（施工 LV-70）：作废，免得隔了很久又把旧话说一遍。
    /// 付费的、主人的、补谢、人对 AI 说话的不设这个期限。
    pub(super) fn expire_parked(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        let Some(id) = self
            .parked
            .iter()
            .find(|round| expiry(round, &self.config).is_some_and(|at| at <= now))
            .map(|round| round.id)
        else {
            return false;
        };
        self.drop_parked(now, Some(id), Why::Late, out) > 0
    }

    pub(super) fn expire_parked_due(&self) -> Option<u64> {
        self.parked
            .iter()
            .filter_map(|round| expiry(round, &self.config))
            .min()
    }

    /// 一轮留着的作废：交「打断这一轮」，听到了哪里是它完整播完的那几句（人声打断时让它播完的那一句也算），加上停下的那一句播到
    /// 的地方。
    pub(super) fn discard(&mut self, now: u64, round: &Round, why: Why, out: &mut Vec<Action>) {
        let mut reached = round.reached();
        if let Some(playing) = &self.playing
            && playing.finishing
            && playing.round == round.id
            && !matches!(why, Why::Hush | Why::Switch)
        {
            reached.done.push(playing.id);
        }
        out.push(Action::Interrupt {
            round: round.id,
            reached,
        });
        note(out, What::Interrupt(round.id), why, 0);
        let wait = self.wait;
        self.close(now, round, Closing::Cut, out);
        self.wait = wait;
    }

    /// 留着的轮后端说结束了、排着的也空了（被打断的就是最后一句，并且让它播完了）：就地按正常结束收尾。
    pub(super) fn settle_parked(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        let playing = self.playing.as_ref().map(|playing| playing.round);
        let Some(index) = self.parked.iter().position(|round| {
            round.ending != Ending::No
                && round.queue.is_empty()
                && round.waits.is_none()
                && playing != Some(round.id)
        }) else {
            return false;
        };
        let round = self.parked.remove(index);
        let closing = if round.ending == Ending::Timeout {
            Closing::TimedOut
        } else {
            Closing::Done
        };
        // 收尾不动正在跑的那一轮在等的间隔。
        let wait = self.wait;
        self.close(now, &round, closing, out);
        self.wait = wait;
        if self.parked.is_empty() {
            self.gate = None;
        }
        true
    }

    /// 收到一句话的判断：结束不早于打断它的那一次人声开口的，算那句话的结果。
    pub(super) fn gate_judged(&mut self, end: u64) {
        if let Some(gate) = self.gate.as_mut()
            && end >= gate.onset
        {
            gate.known = true;
        }
    }

    /// 那句话的结果有了没有（没有留着的轮算有了）：到了，或者那一次人声结束以后过了 `resume_wait`。
    pub(super) fn gate_open(&self, now: u64) -> bool {
        match self.gate {
            None => true,
            Some(gate) if gate.known => true,
            Some(_) => self.gate_due().is_some_and(|due| now >= due),
        }
    }

    /// 等结果最晚等到什么时候：那一次人声已经结束了才有。
    pub(super) fn gate_due(&self) -> Option<u64> {
        let gate = self.gate.filter(|gate| !gate.known)?;
        if self.voice.is_some() {
            return None;
        }
        let end = self.voice_end.filter(|end| *end >= gate.onset)?;
        Some(end.saturating_add(self.config.resume_wait))
    }

    /// 这一类留着的轮在 `parked` 里的位置；扣着的（施工 LV-83）还轮不到。
    pub(super) fn parked_index(&self, reason: Reason) -> Option<usize> {
        self.parked
            .iter()
            .position(|round| round.waits.is_none() && class(round.place) == class(reason))
    }

    /// 这一类留着的轮（ORDER 里看队头用）：占的位置要和问的一样（点名和普通同一类，但规则不同）。
    pub(super) fn parked_as(&self, reason: Reason) -> Option<&Round> {
        self.parked_index(reason)
            .and_then(|index| self.parked.get(index))
            .filter(|round| round.place == reason)
    }

    /// 接着说第 `index` 个留着的轮：回到正在跑的一轮，排着的句子重新起算等空档。
    pub(super) fn resume_parked(&mut self, now: u64, index: usize, out: &mut Vec<Action>) {
        if index >= self.parked.len() {
            return;
        }
        let mut round = self.parked.remove(index);
        self.resumed = Some(round.id);
        if let Some(gate) = self.gate.filter(|gate| !gate.known) {
            round.late = Some((gate.onset, now));
        }
        round.activity = now;
        for queued in &mut round.queue {
            queued.since = queued.since.max(now);
        }
        let (id, reason) = (round.id, round.reason);
        self.round = Some(round);
        self.wait = None;
        if self.parked.is_empty() {
            self.gate = None;
        }
        out.push(Action::Resume { round: id });
        note(out, What::Resume(id), Why::Rule(reason), 0);
    }
}

#[cfg(test)]
mod tests;
