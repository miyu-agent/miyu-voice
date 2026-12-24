//! 一轮：回答的后端交来的事件（开始、句子、工具、结束）、播放交来的事件（开始播、播完、被停下），过期、超时和收尾。
//!
//! 后端和播放的事件来得不合常理时（不属于正在跑的那一轮、同一句来两次、播完了一句没播过的、同一句播完两次、一轮永远
//! 不结束、播放永远不报播完），场控不崩、不卡住：记一笔，回到说得通的状态。

use std::collections::VecDeque;

use super::ask::Waiting;
use super::revise::Hold;
use super::start::PaidPost;
use super::{
    AiEnd, DONE_MAX, Floor, QUEUE_MAX, RECENT_MAX, SENTENCE_TEXT_MAX, SPOKEN_TEXT_MAX, clip, note,
    push_capped,
};
use crate::{Action, Odd, Previous, Reached, Reason, Sentence, What, Why};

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
    /// 请宿主写的那几条（施工 LV-70）：普通的，播出第一句以前有人说话要收回。
    pub(super) asked: Vec<Waiting>,
    /// 最近一次被人声打断、留下的时刻（施工 LV-70）：普通的、点名的留得太久作废。
    pub(super) parked_at: u64,
    /// 头一次真的出声的时刻：播放那一头报过开始播（施工 LV-76）。交出「播这一句」到出声之间有一小段，正好这时有人开口的，一
    /// 个字都没人听到，不算说到一半被打断。
    pub(super) sounded: Option<u64>,
    /// 占哪一种原因的位置（留着的时候排在哪、多久作废）：被打断以后再开的一轮是原来那一轮的，别的就是 `reason`（施工 LV-76）。
    pub(super) place: Reason,
    /// 被打断以后再开的，连着第几次；别的是 0（施工 LV-76）。
    pub(super) cuts: u32,
    /// 还没出声人又说了一句，以前写的扣着（施工 LV-83）。
    pub(super) waits: Option<Hold>,
    /// 等结果超时、当成没有字接着说了的（施工 LV-76）：打断它的那次人声开口的时刻、接着说的时刻。结束在这中间的话认得慢，这
    /// 时才认出来，还是那次的结果。
    pub(super) late: Option<(u64, u64)>,
    /// 最近一次停下、放回最前面的那一句和它播了多久（施工 LV-76：作废时听到了哪里）。
    pub(super) held: Option<(u64, u64)>,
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
            asked: Vec::new(),
            parked_at: 0,
            sounded: None,
            place: reason,
            cuts: 0,
            waits: None,
            late: None,
            held: None,
        }
    }
}

impl Round {
    /// 扣着的放开（施工 LV-83）：从现在起等空档。没扣着的不动。
    pub(super) fn free(&mut self, now: u64) {
        if self.waits.take().is_some() {
            for queued in &mut self.queue {
                queued.since = queued.since.max(now);
            }
        }
    }

    /// 结束在 `end` 的一句话，是等到超时那一次的结果，现在才认出来（[`Round::late`]）。
    pub(super) fn was_late(&self, end: u64) -> bool {
        self.late
            .is_some_and(|(from, to)| (from..=to).contains(&end))
    }

    /// 听到了哪里：完整播完的那几句，加上停下、放回最前面的那一句播到的地方。
    pub(super) fn reached(&self) -> Reached {
        let head = self.queue.front().map(|queued| queued.id);
        Reached {
            done: self.done.clone(),
            cut: self.held.filter(|(id, _)| head == Some(*id)),
        }
    }

    /// 人对 AI 说的话能不能并进它：后端还没说结束，不是文字单位的轮、补上名字的轮。
    pub(super) fn merges(&self) -> bool {
        self.ending == Ending::No && !self.keeps()
    }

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
    /// 编号是 `id` 的轮：正在跑的那一轮，或者留着的轮（施工 LV-47：后端的事件、句子、播放照旧收）。
    fn this_round(&mut self, id: u64) -> Option<&mut super::Round> {
        if self.round.as_ref().is_some_and(|round| round.id == id) {
            return self.round.as_mut();
        }
        self.parked.iter_mut().find(|round| round.id == id)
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
            self.set_aside(now, id, out);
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
                    round.sounded.get_or_insert(now);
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
                round.sounded.get_or_insert(now);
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
                // 时长早过了：当它出过声。
                let round = self.playing.as_ref().map(|playing| playing.round);
                if let Some(round) = round.and_then(|id| self.this_round(id)) {
                    round.sounded.get_or_insert(now);
                }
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

    /// 后端说结束了（或者超时），排着的也播完、过期了：收尾。
    pub(super) fn finish(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        let Some(round) = self.round.as_ref() else {
            return false;
        };
        let playing = self
            .playing
            .as_ref()
            .is_some_and(|playing| playing.round == round.id);
        if round.ending == Ending::No || !round.queue.is_empty() || round.waits.is_some() || playing
        {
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
        self.unanswered(now, round.id, closing, out);
        if !round.owed.is_empty() {
            self.check_thanks(round, out);
        }
    }
}

mod timeout;

#[cfg(test)]
mod tests;
