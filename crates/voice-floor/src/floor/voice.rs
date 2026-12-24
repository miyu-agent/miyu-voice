//! 压低和打断：人声开口、停一下、接着说、结束；这一次人声区间里攒够 `cut_after`（默认 800 毫秒）的人声就停下（停着的时候不算，施工 LV-6），
//! 剩下不到 500 毫秒让它播完，准备时人声超过 8 秒句子过期（文字单位的轮、补上名字的轮不过期，施工 LV-36），「让它停」，
//! 「对它说」的开和关。施工 LV-62 起能留着的轮正在播一句时，人一开口就停下这一句（`onset.rs`），不压低；这里管剩下的几种。
//!
//! 听的事件带人声真实的时刻（调用者已经把晚于现在的夹到现在）：攒的人声和人声结束的时刻都照它算，不照事件到的时刻。

use super::{Floor, Voice, note};
use crate::{Action, Previous, What, Why};

/// 为什么打断这一轮。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cause {
    /// 这一次人声区间里攒够了 `cut_after` 的人声：带着攒了多少。
    Voice(u64),
    /// 「让它停」。
    Hush,
    /// 「对它说」打开时 AI 正在说。
    Address,
    /// 换了会话（施工 LV-11）。
    Switch,
    /// 后端一直不说话，收住这一轮（施工 LV-19）。
    Cancel,
    /// 一轮说到了最多说多久（施工 LV-23）：只在没有在播的句子时用。
    Cap,
    /// 等结果超时、已经接着说了，打断它的那句话这时才认出来（施工 LV-76）。
    Heard,
}

impl Floor {
    /// 有人开口了（`at` 是真实开口的时刻）：能留着的轮正在播一句的，现在（`now`）就停下这一句（施工 LV-62）；别的 AI 正在播
    /// 就压低音量，不停。
    pub(super) fn onset(&mut self, now: u64, at: u64, out: &mut Vec<Action>) {
        if self.voice.is_some() {
            note(out, What::Ignore, Why::Odd(crate::Odd::DoubleOnset), 0);
            return;
        }
        self.voice = Some(Voice {
            onset: at,
            heard: 0,
            since: Some(at),
            last: at,
            decided: false,
            held: false,
        });
        if self.stop_at_onset(now, out) {
            return;
        }
        if self.playing.is_some() && !self.ducked {
            self.ducked = true;
            out.push(Action::Duck);
            note(out, What::Duck, Why::Onset, 0);
        }
    }

    /// 人声停了一下：这一截攒进去，停着的时候不到点。音量不恢复。
    pub(super) fn pause(&mut self, at: u64, out: &mut Vec<Action>) {
        let Some(voice) = self.voice.as_mut() else {
            note(
                out,
                What::Ignore,
                Why::Odd(crate::Odd::PauseWithoutOnset),
                0,
            );
            return;
        };
        let Some(since) = voice.since else {
            note(out, What::Ignore, Why::Odd(crate::Odd::DoublePause), 0);
            return;
        };
        let at = at.max(voice.last);
        voice.heard = voice.heard.saturating_add(at.saturating_sub(since));
        voice.since = None;
        voice.last = at;
    }

    /// 停了一下以后又接着说了：从 `at` 起算新的一截。
    pub(super) fn resume(&mut self, at: u64, out: &mut Vec<Action>) {
        let Some(voice) = self.voice.as_mut() else {
            note(
                out,
                What::Ignore,
                Why::Odd(crate::Odd::ResumeWithoutOnset),
                0,
            );
            return;
        };
        if voice.since.is_some() {
            note(
                out,
                What::Ignore,
                Why::Odd(crate::Odd::ResumeWithoutPause),
                0,
            );
            return;
        }
        let at = at.max(voice.last);
        voice.since = Some(at);
        voice.last = at;
    }

    /// 人声结束了（`at` 是真实结束的时刻）：压低着的恢复音量。人声结束的时刻记 `at`（不早于这个区间里收到过的时刻，也不早于
    /// 上一次记的），各种间隔从它算。没有开口就来的结束也记下（宁可多等一会儿）。
    pub(super) fn quiet(&mut self, at: u64, out: &mut Vec<Action>) {
        let end = self.voice.map_or(at, |voice| at.max(voice.last));
        self.voice_end = Some(self.voice_end.map_or(end, |before| before.max(end)));
        let Some(voice) = self.voice.take() else {
            note(
                out,
                What::Ignore,
                Why::Odd(crate::Odd::QuietWithoutOnset),
                0,
            );
            return;
        };
        if self.ducked {
            self.ducked = false;
            out.push(Action::Unduck);
            note(
                out,
                What::Unduck,
                Why::VoiceEnded,
                end.saturating_sub(voice.onset),
            );
        }
    }

    /// AI 是不是「在说」：正在播（被打断以后让它播完的那一句不算，已经打断过了），或者这一轮已经开始播、不在用工具、没有扣着
    /// （施工 LV-83）。
    pub(super) fn ai_speaking(&self) -> bool {
        if let Some(playing) = &self.playing {
            return !playing.finishing;
        }
        self.round
            .as_ref()
            .is_some_and(|round| round.played > 0 && !round.working && round.waits.is_none())
    }

    /// 攒够 `cut_after` 人声的时候（停着的时候不到点）、开口 8 秒的时候各看一次。开口时停下的那一句还没定的（施工 LV-62），
    /// 攒够了照样留着这一轮。
    pub(super) fn watch_voice(&mut self, now: u64, out: &mut Vec<Action>) -> bool {
        let Some(voice) = self.voice else {
            return false;
        };
        let lasted = now.saturating_sub(voice.onset);
        let heard = voice.heard(now);
        if !voice.decided && voice.since.is_some() && heard >= self.config.cut_after {
            self.voice = Some(Voice {
                decided: true,
                ..voice
            });
            if self.recallable() {
                // 普通的请了、还没播出第一句：收回，等人说完再请（施工 LV-70，`ask.rs`）。
                self.recall(now, heard, out);
            }
            if self.ai_speaking() || self.holding().is_some() {
                self.cut_off(now, Cause::Voice(heard), out);
            }
            return true;
        }
        if !voice.held && lasted >= self.config.hold_voice {
            self.voice = Some(Voice {
                held: true,
                ..voice
            });
            if let Some(round) = self.round.as_mut()
                && round.played == 0
                && !round.queue.is_empty()
                && !round.keeps()
                && round.waits.is_none()
            {
                let ids: Vec<u64> = round.queue.drain(..).map(|queued| queued.id).collect();
                let count = ids.len();
                out.push(Action::Unsaid { ids });
                note(out, What::Unsaid(count), Why::LongVoice, lasted);
            }
            return true;
        }
        false
    }

    /// 攒够 `cut_after` 人声、开口 8 秒什么时候到（到了会有事做的才算）。攒够的时刻是「这一截的开始，加上还差多少」；停着的时候
    /// 不到点。
    pub(super) fn voice_due(&self) -> Option<u64> {
        let voice = self.voice?;
        let cut = voice
            .since
            .filter(|_| {
                !voice.decided
                    && (self.ai_speaking() || self.holding().is_some() || self.recallable())
            })
            .map(|since| {
                let left = self.config.cut_after.saturating_sub(voice.heard);
                since.saturating_add(left)
            });
        let hold = (!voice.held
            && self.round.as_ref().is_some_and(|round| {
                round.played == 0
                    && !round.queue.is_empty()
                    && !round.keeps()
                    && round.waits.is_none()
            }))
        .then(|| voice.onset.saturating_add(self.config.hold_voice));
        match (cut, hold) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// 打断这一轮：正在播的停掉（人声打断时剩下不到 500 毫秒的让它播完），排着的丢掉，交出「打断这一轮」，带着听到了哪里。
    /// 人声打断的、原因能留着的（施工 LV-47）不打断，留着（`park.rs`）。
    pub(super) fn cut_off(&mut self, now: u64, cause: Cause, out: &mut Vec<Action>) {
        if let Cause::Voice(heard) = cause
            && self
                .round
                .as_ref()
                .is_some_and(|round| super::park::parkable(round.reason))
        {
            let onset = self.voice.map_or(now, |voice| voice.onset);
            self.park(now, heard, onset, out);
            return;
        }
        let (why, waited) = match cause {
            Cause::Voice(lasted) => (Why::Persisted, lasted),
            Cause::Hush => (Why::Hush, 0),
            Cause::Address => (Why::AddressOn, 0),
            Cause::Switch => (Why::Switch, 0),
            Cause::Cancel => (Why::Cancel, 0),
            Cause::Cap => (Why::Capped, 0),
            Cause::Heard => (Why::Heard, 0),
        };
        let current = self.round.as_ref().map(|round| round.id);
        let mut reached = self
            .round
            .as_ref()
            .map(super::Round::reached)
            .unwrap_or_default();
        if let Some(playing) = self.playing.as_mut() {
            let started = playing.started.unwrap_or(playing.emitted);
            let played = now.saturating_sub(started).min(playing.duration);
            let left = playing.duration - played;
            let ours = current == Some(playing.round);
            if matches!(cause, Cause::Voice(_) | Cause::Heard) && left < self.config.nearly_done {
                if ours && !playing.finishing {
                    playing.finishing = true;
                    reached.done.push(playing.id);
                    note(out, What::LetFinish(playing.id), why, waited);
                }
            } else if ours || !playing.finishing || matches!(cause, Cause::Hush | Cause::Switch) {
                if ours {
                    reached.cut = Some((playing.id, played));
                }
                out.push(Action::Stop);
                note(out, What::Stop, why, waited);
                self.end_playing(now, false);
            }
        }
        // 开口时停下的那一句（施工 LV-62）跟着这一轮作废。
        self.stopped = None;
        if let Some(round) = self.round.take() {
            let id = round.id;
            out.push(Action::Interrupt { round: id, reached });
            note(out, What::Interrupt(id), why, waited);
            self.previous = match cause {
                Cause::Hush => Previous::Hushed,
                Cause::Cancel => Previous::Cancelled,
                Cause::Cap => Previous::Capped,
                _ => Previous::Interrupted,
            };
            self.close(now, &round, super::round::Closing::Cut, out);
        }
        self.wait = None;
    }

    /// 「让它停」：立刻停下、打断这一轮；留着的轮作废（施工 LV-47）；等着的文字、队里排着的单位和欠的补谢都清掉（施工
    /// LV-36）；之后一段时间不开始普通的文字单位、不确定、安静了很久。
    pub(super) fn hush(&mut self, now: u64, out: &mut Vec<Action>) {
        self.hush_until = Some(now.saturating_add(self.config.hush));
        let parked = self.drop_parked(now, None, Why::Hush, out);
        if self.playing.is_some() || self.round.is_some() {
            self.cut_off(now, Cause::Hush, out);
        } else if parked == 0 {
            note(out, What::Ignore, Why::Hush, 0);
        }
        // 被打断以后要开的一轮也不开了（施工 LV-76）。
        self.pending.cutoff = None;
        // 打断的那一轮收尾时可能刚记下要补上名字：一起清掉。
        self.clear_units();
    }

    /// 收住正在跑的这一轮（施工 LV-19，[`crate::Event::Cancel`]）：欠的致谢不补（引起它的那几条不再回），再走打断的路；
    /// `close` 照「被打断」收尾，所以不翻倍。不设「让它停」之后的那段时间。不属于正在跑的那一轮的只记一笔。
    pub(super) fn cancel(&mut self, now: u64, id: u64, out: &mut Vec<Action>) {
        if let Some(round) = self.round.as_mut().filter(|round| round.id == id) {
            round.owed.clear();
            self.cut_off(now, Cause::Cancel, out);
            return;
        }
        // 留着的轮也能收住（施工 LV-47）：照样作废。
        for round in self.parked.iter_mut().filter(|round| round.id == id) {
            round.owed.clear();
        }
        if self.drop_parked(now, Some(id), Why::Cancel, out) == 0 {
            self.not_this_round(id, out);
        }
    }

    /// 「对它说」：打开时留着的轮一律作废（施工 LV-69：不管 AI 此刻在不在播，不然人说完以后它又把旧话说一遍），AI 正在说就
    /// 停下、打断这一轮；在人说话中途被关掉就让听的那一头就地结束这一句。
    pub(super) fn address(&mut self, now: u64, on: bool, out: &mut Vec<Action>) {
        if on {
            self.drop_parked(now, None, Why::AddressOn, out);
            self.pending.cutoff = None;
            if self.ai_speaking() {
                self.cut_off(now, Cause::Address, out);
            }
        } else if let Some(voice) = self.voice {
            out.push(Action::EndUtterance);
            note(
                out,
                What::EndUtterance,
                Why::AddressOff,
                now.saturating_sub(voice.onset),
            );
        }
    }
}

#[cfg(test)]
mod tests;
