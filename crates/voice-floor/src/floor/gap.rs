//! 说之前停多久：间隔表，和「播这一句」唯一的出口。
//!
//! 间隔从「上一个声音结束」算起。回应刚对它说完话的人（这一轮是第 1 种开始的，或者有人对它说的话并进了这一轮），并且
//! 人声比 AI 的声音结束得晚：从人声结束算，200 到 600 毫秒。同一轮里句和句之间：0。其余从人声和 AI 的声音里结束得晚的那个
//! 算：1000 到 2500 毫秒，上一轮连续说了 15 秒以上时 2000 到 4000 毫秒。之前没有任何声音：立刻。
//!
//! 被打断、「让它停」、过期、不说话以后，这一轮都结束了，下一句一定属于另一轮，所以一定走上面的某一行，没有零间隔的路径。
//!
//! 人一开口就停下的那一句、人声是短的一声（施工 LV-62，`onset.rs`）：这一轮没有结束，从人声结束算过 `after_short`（300 毫秒）
//! 重播它，记成同一轮里接着说。

use super::config::Span;
use super::round::{Round, slot};
use super::{Floor, Playing, Wait, note};
use crate::{Action, Reason, Row, What, Why};

/// 这种原因的一轮说了话，哪一种的最短间隔恢复原值（施工 LV-73，冷却数组里的位置）：不确定、人对 AI 说话的恢复「不确定」的（在和
/// 人说话，下一句没说清对谁说的多半还是对它说的），安静了很久的恢复它自己的；回文字的（付费、点名、普通、主人的单位、补谢）都
/// 不恢复：直播里隔一会儿就回一条，不然翻的倍永远攒不起来。
fn revives(reason: Reason) -> Option<usize> {
    match reason {
        Reason::Addressed => slot(Reason::Unsure),
        reason => slot(reason),
    }
}

impl Floor {
    /// 「播这一句」唯一的出口：没有人声、没有在播、这一轮有排着的句子，并且间隔表要的时间到了，就播最前面那一句。
    /// 要等的间隔随机取一次留着，同一个情况（同一轮、同一行、同一个起点）不重取。短的一声以后重播开口时停下的那一句（施工
    /// LV-62）不取间隔，到 `replay_at` 的时刻播。
    pub(super) fn release(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        if self.voice.is_some() || self.playing.is_some() {
            return false;
        }
        let Some(round) = self.round.as_ref() else {
            return false;
        };
        if round.queue.is_empty() || round.waits.is_some() {
            return false;
        }
        let id = round.id;
        let first = self.first_after(round);
        let (row, from, at) = if let Some(at) = self.replay_at() {
            (Row::SameRound, self.voice_end, at)
        } else {
            let (row, from) = self.row(round);
            let target = self.target(id, row, from);
            let at = from.map_or(now, |from| from.saturating_add(target));
            (row, from, at.max(first))
        };
        if now < at {
            return false;
        }
        let waited = from.map_or(0, |from| now.saturating_sub(from));
        let Some(round) = self.round.as_mut() else {
            return false;
        };
        let Some(head) = round.queue.pop_front() else {
            return false;
        };
        round.played += 1;
        round.activity = now;
        let reason = round.reason;
        if !head.before_tool {
            // 工具回来以后的句子播出去了：不再是「AI 在做事」。
            round.working = false;
        }
        self.playing = Some(Playing {
            id: head.id,
            round: id,
            duration: head.duration,
            emitted: now,
            started: None,
            spoken_before: round.spoken,
            to_person: round.to_person,
            finishing: false,
            text: head.text,
        });
        // 真的说了话：「它选择不说」翻的倍，和这一轮有关的那一种恢复原值（施工 LV-73）；之前那句不确定的语音也过了时候。
        if let Some(slot) = revives(reason) {
            self.doubled[slot] = 0;
        }
        self.pending.unsure = None;
        self.wait = None;
        self.replayed(head.id);
        out.push(Action::Play { id: head.id });
        note(out, What::Play(head.id), Why::Row(row), waited);
        true
    }

    /// 排在最前面那一句什么时候能播（只看间隔；有人声、正在播时是 `None`）。
    pub(super) fn release_due(&self) -> Option<u64> {
        if self.voice.is_some() || self.playing.is_some() {
            return None;
        }
        if let Some(at) = self.replay_at() {
            return Some(at);
        }
        let round = self.round.as_ref()?;
        if round.queue.is_empty() || round.waits.is_some() {
            return None;
        }
        let first = self.first_after(round);
        let wait = self.wait.filter(|wait| wait.round == round.id)?;
        let at = wait.from.map_or(0, |from| from.saturating_add(wait.target));
        (wait.from.is_some() || first > 0).then(|| at.max(first))
    }

    /// 这一轮下一句按间隔表的哪一行、从什么时候算。
    fn row(&self, round: &Round) -> (Row, Option<u64>) {
        let voice_end = self.voice_end;
        let ai = self.ai_end;
        if let Some(ai) = ai
            && ai.round == round.id
        {
            // 同一轮接着说。用过工具、或者被打断留着以后接着说的（施工 LV-47），其间又有人说了话的，按另一轮算（等人声结束
            // 再按表）。
            let voice_since = voice_end.is_some_and(|end| end > ai.at);
            if (round.tools == 0 && self.resumed != Some(round.id)) || !voice_since {
                return (Row::SameRound, Some(ai.at));
            }
        }
        if round.to_person
            && let Some(end) = voice_end
            && ai.is_none_or(|ai| end >= ai.at)
        {
            return (Row::Reply, Some(end));
        }
        let from = match (voice_end, ai.map(|ai| ai.at)) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        match from {
            None => (Row::Fresh, None),
            Some(from) => {
                let long = ai.is_some_and(|ai| ai.spoken >= self.config.long_round);
                let row = if long { Row::AfterLong } else { Row::NextRound };
                (row, Some(from))
            }
        }
    }

    /// 这一行要等多久：同一个情况取过的数接着用，不同的重取。
    fn target(&mut self, round: u64, row: Row, from: Option<u64>) -> u64 {
        if let Some(wait) = self.wait
            && wait.round == round
            && wait.row == row
            && wait.from == from
        {
            return wait.target;
        }
        let span = match row {
            Row::Reply => self.config.reply,
            Row::NextRound => self.config.next_round,
            Row::AfterLong => self.config.after_long,
            Row::SameRound | Row::Fresh => Span { min: 0, max: 0 },
        };
        let target = if span.max == 0 {
            0
        } else {
            self.rng.within(span)
        };
        self.wait = Some(Wait {
            round,
            row,
            from,
            target,
        });
        target
    }
}

#[cfg(test)]
mod tests;
