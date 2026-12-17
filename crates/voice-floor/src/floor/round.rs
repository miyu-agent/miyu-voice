//! 一轮：回答的后端交来的事件（开始、句子、工具、结束）、播放交来的事件（开始播、播完、被停下），过期、超时和收尾。
//!
//! 后端和播放的事件来得不合常理时（不属于正在跑的那一轮、同一句来两次、播完了一句没播过的、同一句播完两次、一轮永远
//! 不结束、播放永远不报播完），场控不崩、不卡住：记一笔，回到说得通的状态。

use std::collections::VecDeque;

use super::start::PaidPost;
use super::{
    AiEnd, DONE_MAX, Floor, QUEUE_MAX, RECENT_MAX, SENTENCE_TEXT_MAX, SPOKEN_TEXT_MAX, clip, note,
    push_capped,
};
use crate::{Action, Odd, Previous, Reason, Sentence, What, Why};

/// 正在跑的一轮。
#[derive(Debug, Clone)]
pub(super) struct Round {
    pub(super) id: u64,
    pub(super) reason: Reason,
    /// 回的是哪几行（开始时的，加上并进来的）。
    pub(super) lines: Vec<String>,
    /// 是不是在回应说话的人：第 1 种开始的，或者有人对它说的话并进来了。
    pub(super) to_person: bool,
    /// 排着的句子。
    pub(super) queue: VecDeque<Queued>,
    /// 完整播完的句子的编号。
    pub(super) done: Vec<u64>,
    /// 后端一共交来了几句。
    pub(super) produced: usize,
    /// 播出去了几句（交出过「播这一句」的）。
    pub(super) played: usize,
    /// 一共说了多久（毫秒）。
    pub(super) spoken: u64,
    /// AI 在做事：开始用工具以后，到工具回来以后的句子播出去以前。
    pub(super) working: bool,
    /// 开始用过几次工具。
    pub(super) tools: u32,
    /// 开始了还没回来的工具。
    pub(super) open_tools: u32,
    /// 后端说过结束没有、或者超时了。
    pub(super) ending: Ending,
    /// 最近一次和这一轮有关的事件的时间。
    pub(super) activity: u64,
    /// 付费的文字开始的一轮：要致谢的那几条。
    pub(super) owed: Vec<PaidPost>,
    /// 播出去的句子连起来（只有要致谢的一轮才留）。
    pub(super) text: String,
    /// 主人直接对 AI 说的（施工 LV-23）：不受一轮最多说多久的闸管。
    pub(super) direct: bool,
}

/// 排着的一句。
#[derive(Debug, Clone)]
pub(super) struct Queued {
    pub(super) id: u64,
    pub(super) text: String,
    pub(super) duration: u64,
    /// 从什么时候起在等空档：交来的时间；同一轮前一句播完时重新起算（排在前一句后面不算等不到空档）。
    pub(super) since: u64,
    /// 「开始用工具」之前交来的（照常播完）。
    pub(super) before_tool: bool,
}

/// 一轮怎么到头的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ending {
    /// 还没有。
    No,
    /// 后端说结束了。
    Backend,
    /// 太久没有事件，当作结束。
    Timeout,
}

/// 收尾的方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Closing {
    /// 后端说结束了，排着的都播完或者过期了。
    Done,
    /// 超时。
    TimedOut,
    /// 被打断、「让它停」。
    Cut,
}

impl Round {
    pub(super) fn new(
        id: u64,
        reason: Reason,
        lines: Vec<String>,
        now: u64,
        owed: Vec<PaidPost>,
    ) -> Round {
        Round {
            id,
            reason,
            lines,
            to_person: matches!(reason, Reason::Addressed | Reason::Owner),
            queue: VecDeque::new(),
            done: Vec::new(),
            produced: 0,
            played: 0,
            spoken: 0,
            working: false,
            tools: 0,
            open_tools: 0,
            ending: Ending::No,
            activity: now,
            owed,
            text: String::new(),
            direct: false,
        }
    }
}

impl Round {
    /// 文字单位的轮、补上名字的轮（施工 LV-36）：排着的句子不因为等空档、等人声说完太久而丢，人对 AI 说的话也不并进它。
    pub(super) fn keeps(&self) -> bool {
        matches!(
            self.reason,
            Reason::Paid | Reason::Named | Reason::Plain | Reason::Thanks | Reason::Owner
        )
    }
}

/// 不确定、安静了很久在冷却数组里的位置（施工 LV-36 起普通的文字不翻倍、不记）。
pub(super) fn slot(reason: Reason) -> Option<usize> {
    match reason {
        Reason::Unsure => Some(0),
        Reason::Silence => Some(1),
        _ => None,
    }
}

impl Floor {
    /// 正在跑的那一轮，并且编号是 `id`。
    fn this_round(&mut self, id: u64) -> Option<&mut super::Round> {
        self.round.as_mut().filter(|round| round.id == id)
    }

    pub(super) fn round_started(&mut self, now: u64, id: u64, out: &mut Vec<Action>) {
        match self.this_round(id) {
            Some(round) => round.activity = now,
            None => self.not_this_round(id, out),
        }
    }

    /// 不属于正在跑的那一轮的后端事件：换会话以前的轮只记一笔（施工 LV-11），别的算不合常理。
    pub(super) fn not_this_round(&self, id: u64, out: &mut Vec<Action>) {
        let why = if self.old_round(id) {
            Why::Switch
        } else {
            Why::Odd(Odd::NotThisRound)
        };
        note(out, What::Ignore, why, 0);
    }

    /// 出了一句要说的话：属于正在跑的那一轮的排上；不属于的（已经结束的、没开始过的）交「没说出来」。
    pub(super) fn sentence(&mut self, now: u64, sentence: &Sentence, out: &mut Vec<Action>) {
        let playing = self.playing.as_ref().map(|playing| playing.id);
        if self.old_round(sentence.round) && self.this_round(sentence.round).is_none() {
            // 换会话以前的轮迟到的一句：那一轮已经整个打断、告诉过了，不再交「没说出来」（施工 LV-11）。
            note(out, What::Ignore, Why::Switch, 0);
            return;
        }
        let Some(round) = self.this_round(sentence.round) else {
            out.push(Action::Unsaid {
                ids: vec![sentence.id],
            });
            note(out, What::Unsaid(1), Why::Odd(Odd::NotThisRound), 0);
            return;
        };
        round.activity = now;
        let odd = if round.ending != Ending::No {
            Some(Odd::AlreadyEnded)
        } else if round.queue.len() >= QUEUE_MAX {
            Some(Odd::QueueFull)
        } else {
            None
        };
        let seen = playing == Some(sentence.id)
            || round.done.contains(&sentence.id)
            || round.queue.iter().any(|queued| queued.id == sentence.id);
        if seen {
            note(out, What::Ignore, Why::Odd(Odd::Duplicate), 0);
            return;
        }
        if let Some(odd) = odd {
            out.push(Action::Unsaid {
                ids: vec![sentence.id],
            });
            note(out, What::Unsaid(1), Why::Odd(odd), 0);
            return;
        }
        round.produced += 1;
        round.queue.push_back(Queued {
            id: sentence.id,
            text: clip(&sentence.text, SENTENCE_TEXT_MAX),
            duration: sentence.duration,
            since: now,
            before_tool: false,
        });
    }

    /// 开始用工具、工具回来了。
    pub(super) fn tool(&mut self, now: u64, id: u64, started: bool, out: &mut Vec<Action>) {
        if self.this_round(id).is_none() {
            self.not_this_round(id, out);
            return;
        }
        let Some(round) = self.this_round(id) else {
            return;
        };
        round.activity = now;
        if started {
            round.tools = round.tools.saturating_add(1);
            round.open_tools = round.open_tools.saturating_add(1);
            round.working = true;
            for queued in &mut round.queue {
                queued.before_tool = true;
            }
        } else if round.open_tools == 0 {
            note(out, What::Ignore, Why::Odd(Odd::NoTool), 0);
        } else {
            round.open_tools -= 1;
        }
    }

    pub(super) fn round_ended(&mut self, now: u64, id: u64, out: &mut Vec<Action>) {
        if self.this_round(id).is_none() {
            self.not_this_round(id, out);
            return;
        }
        let Some(round) = self.this_round(id) else {
            return;
        };
        round.activity = now;
        if round.ending == Ending::No {
            round.ending = Ending::Backend;
        } else {
            note(out, What::Ignore, Why::Odd(Odd::AlreadyEnded), 0);
        }
    }

    pub(super) fn play_started(&mut self, now: u64, id: u64, out: &mut Vec<Action>) {
        let old = self.old_sentence(id);
        match self.playing.as_mut() {
            Some(playing) if playing.id == id && playing.started.is_none() => {
                playing.started = Some(now);
                let round = playing.round;
                if let Some(round) = self.this_round(round) {
                    round.activity = now;
                }
            }
            _ if old => note(out, What::Ignore, Why::Switch, 0),
            _ => note(out, What::Ignore, Why::Odd(Odd::NotPlaying), 0),
        }
    }

    /// 播完了、被停下了。我们自己停下的那一句晚到的「被停下了」不记。
    pub(super) fn play_ended(&mut self, now: u64, id: u64, stopped: bool, out: &mut Vec<Action>) {
        if self
            .playing
            .as_ref()
            .is_some_and(|playing| playing.id == id)
        {
            self.end_playing(now, !stopped);
            return;
        }
        if self.recent.contains(&id) {
            if !stopped {
                let why = if self.old_sentence(id) {
                    Why::Switch
                } else {
                    Why::Odd(Odd::TwiceEnded)
                };
                note(out, What::Ignore, why, 0);
            }
            return;
        }
        let why = if self.old_sentence(id) {
            Why::Switch
        } else {
            Why::Odd(Odd::NotPlaying)
        };
        note(out, What::Ignore, why, 0);
    }

    /// 正在播的那一句到头了（`completed`：完整播完）。记下 AI 的声音什么时候结束，同一轮排着的句子重新起算等空档。
    pub(super) fn end_playing(&mut self, now: u64, completed: bool) {
        let Some(playing) = self.playing.take() else {
            return;
        };
        let spoken = now.saturating_sub(playing.started.unwrap_or(playing.emitted));
        let mut total = playing.spoken_before.saturating_add(spoken);
        if let Some(round) = self.this_round(playing.round) {
            round.spoken = round.spoken.saturating_add(spoken);
            total = round.spoken;
            round.activity = now;
            if completed {
                if round.done.len() < DONE_MAX {
                    round.done.push(playing.id);
                }
                if !round.owed.is_empty() {
                    let room = SPOKEN_TEXT_MAX.saturating_sub(round.text.chars().count());
                    round.text.push_str(&clip(&playing.text, room));
                }
            }
            for queued in &mut round.queue {
                queued.since = queued.since.max(now);
            }
        }
        if playing.to_person {
            self.hot_mark = Some(self.hot_mark.map_or(now, |mark| mark.max(now)));
        }
        self.ai_end = Some(AiEnd {
            at: now,
            round: playing.round,
            spoken: total,
        });
        push_capped(&mut self.recent, playing.id, RECENT_MAX);
    }

    /// 播放一直不报播完：按时长再多等一会儿，到了当作播完（不算完整播完）。
    pub(super) fn watch_play(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        match self.play_due() {
            Some(due) if now >= due => {
                note(out, What::Ignore, Why::Odd(Odd::PlayTimeout), 0);
                self.end_playing(now, false);
                true
            }
            _ => false,
        }
    }

    pub(super) fn play_due(&self) -> Option<u64> {
        let playing = self.playing.as_ref()?;
        Some(
            playing
                .started
                .unwrap_or(playing.emitted)
                .saturating_add(playing.duration)
                .saturating_add(self.config.play_grace),
        )
    }

    /// 一轮太久没有任何事件：当作结束，排着的交「没说出来」。正在播它的句子时不算。
    pub(super) fn watch_round(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        match self.round_due() {
            Some(due) if now >= due => {}
            _ => return false,
        }
        let Some(round) = self.round.as_mut() else {
            return false;
        };
        round.ending = Ending::Timeout;
        round.activity = now;
        note(out, What::Ignore, Why::Odd(Odd::RoundTimeout), 0);
        if !round.queue.is_empty() {
            let ids: Vec<u64> = round.queue.drain(..).map(|queued| queued.id).collect();
            note(out, What::Unsaid(ids.len()), Why::Odd(Odd::RoundTimeout), 0);
            out.push(Action::Unsaid { ids });
        }
        true
    }

    pub(super) fn round_due(&self) -> Option<u64> {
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
    pub(super) fn expire(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        let limit = self.config.expire;
        let playing = self.playing.as_ref().map(|playing| playing.round);
        let Some(round) = self.round.as_mut() else {
            return false;
        };
        if playing == Some(round.id) || round.keeps() {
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

    pub(super) fn expire_due(&self) -> Option<u64> {
        let round = self.round.as_ref()?;
        if round.keeps()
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

    /// 后端说结束了（或者超时），排着的也播完、过期了：收尾。
    pub(super) fn finish(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        let Some(round) = self.round.as_ref() else {
            return false;
        };
        let playing = self
            .playing
            .as_ref()
            .is_some_and(|playing| playing.round == round.id);
        if round.ending == Ending::No || !round.queue.is_empty() || playing {
            return false;
        }
        let closing = if round.ending == Ending::Timeout {
            Closing::TimedOut
        } else {
            Closing::Done
        };
        if let Some(round) = self.round.take() {
            self.close(now, &round, closing, out);
        }
        true
    }

    /// 一轮到头了：不确定、安静了很久记下这一种上一轮结束的时间，一句话都没有出的，下一次的最短间隔翻倍；付费的单位开始的
    /// 一轮看致谢有没有说到该说的词。
    pub(super) fn close(
        &mut self,
        now: u64,
        round: &Round,
        closing: Closing,
        out: &mut Vec<Action>,
    ) {
        self.wait = None;
        let slot = slot(round.reason);
        if let Some(slot) = slot {
            self.kind_end[slot] = Some(now);
        }
        match closing {
            Closing::Done => {
                self.previous = if round.produced == 0 {
                    if let Some(slot) = slot {
                        self.doubled[slot] = (self.doubled[slot] + 1).min(super::start::DOUBLE_MAX);
                        let interval = self.interval(slot);
                        note(out, What::Double(round.reason, interval), Why::Silent, 0);
                    }
                    Previous::Silent
                } else if round.played == 0 {
                    Previous::Unsaid
                } else {
                    Previous::Spoke
                };
                note(out, What::Finish(round.id), Why::Done, 0);
            }
            Closing::TimedOut => {
                self.previous = Previous::TimedOut;
                note(out, What::Finish(round.id), Why::Odd(Odd::RoundTimeout), 0);
            }
            Closing::Cut => {}
        }
        if !round.owed.is_empty() {
            self.check_thanks(round, out);
        }
    }
}

#[cfg(test)]
mod tests;
