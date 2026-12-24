//! 一轮的超时和过期：太久没有事件当作结束，等不到空档的句子过期（从 `round.rs` 拆出来，施工 LV-47）。只看正在跑的那一轮，
//! 留着的轮不超时、不过期。

use super::super::{Floor, note};
use super::Ending;
use crate::{Action, Odd, What, Why};

impl Floor {
    /// 一轮太久没有任何事件：当作结束，排着的交「没说出来」。正在播它的句子时不算。
    pub(in crate::floor) fn watch_round(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        match self.round_due() {
            Some(due) if now >= due => {}
            _ => return false,
        }
        let Some(round) = self.round.as_mut() else {
            return false;
        };
        round.ending = Ending::Timeout;
        round.activity = now;
        // 扣着的也不等了（施工 LV-83）。
        round.waits = None;
        note(out, What::Ignore, Why::Odd(Odd::RoundTimeout), 0);
        if !round.queue.is_empty() {
            let ids: Vec<u64> = round.queue.drain(..).map(|queued| queued.id).collect();
            note(out, What::Unsaid(ids.len()), Why::Odd(Odd::RoundTimeout), 0);
            out.push(Action::Unsaid { ids });
        }
        true
    }

    pub(in crate::floor) fn round_due(&self) -> Option<u64> {
        let round = self.round.as_ref()?;
        if round.ending == Ending::Timeout
            || self
                .playing
                .as_ref()
                .is_some_and(|playing| playing.round == round.id)
        {
            return None;
        }
        Some(round.activity.saturating_add(self.config.round_idle))
    }

    /// 等不到空档的句子：从等起算超过 8 秒就不播，交「没说出来」。排在同一轮正在播的那一句后面的不算；文字单位的轮、补上
    /// 名字的轮不过期（施工 LV-36）。
    pub(in crate::floor) fn expire(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        let limit = self.config.expire;
        let playing = self.playing.as_ref().map(|playing| playing.round);
        let Some(round) = self.round.as_mut() else {
            return false;
        };
        if playing == Some(round.id) || round.keeps() || round.waits.is_some() {
            return false;
        }
        let late = |since: u64| now >= since.saturating_add(limit);
        let ids: Vec<u64> = round
            .queue
            .iter()
            .filter(|queued| late(queued.since))
            .map(|queued| queued.id)
            .collect();
        if ids.is_empty() {
            return false;
        }
        round.queue.retain(|queued| !late(queued.since));
        let count = ids.len();
        out.push(Action::Unsaid { ids });
        note(out, What::Unsaid(count), Why::Expired, limit);
        true
    }

    pub(in crate::floor) fn expire_due(&self) -> Option<u64> {
        let round = self.round.as_ref()?;
        if round.keeps()
            || round.waits.is_some()
            || self
                .playing
                .as_ref()
                .is_some_and(|playing| playing.round == round.id)
        {
            return None;
        }
        round
            .queue
            .iter()
            .map(|queued| queued.since.saturating_add(self.config.expire))
            .min()
    }
}
