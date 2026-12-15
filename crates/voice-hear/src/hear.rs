//! 听着的那一套：交进来的声音按 [`Config::hop`] 一块块交给人声检测；人声区间里逐窗认人、小片投票、换人的地方切开，
//! 一段段交出单人片段；人声停一下、又接着说的时候报停顿（`pause.rs`，施工 LV-6）。

use std::collections::VecDeque;

use crate::roster::{Roster, Who};
use crate::tally::{Label, Window, as_u64, index};
use crate::{Config, Embedder, Event, Vad};

/// 听着的那一套。`V` 是人声检测，`E` 是声纹提取。
pub struct Hearer<V, E> {
    vad: V,
    embedder: E,
    config: Config,
    roster: Roster,
    /// 还不够一块（[`Config::hop`]）的声音。
    pending: Vec<f32>,
    /// 交给人声检测的采样一共多少个，也就是「现在」的采样位置。
    position: u64,
    /// 没人说话时留着的最近一截声音：报「在说」时往回挪起点要用，最多一块加 [`Vad::lead`]。
    preroll: VecDeque<f32>,
    /// 正在说的那个人声区间。
    talk: Option<Talk>,
    /// 上一个片段在哪里结束、是谁说的：太短的片段沿用它。
    previous: Option<(u64, Option<Who>)>,
    /// 这个人声区间里停一下、接着说的记账。
    pausing: pause::Pausing,
}

/// 一个人声区间（到了 [`Config::max_talk`] 强制切出去以后，后面那一截另起一个）。
struct Talk {
    /// 区间开始的采样位置：窗和小片都从这里起算。
    start: u64,
    /// 报过开口没有。
    told: bool,
    /// 还没交出去的片段从哪里开始。
    piece_start: u64,
    /// 留着的声音：从 `audio_start` 到现在。
    audio: Vec<f32>,
    audio_start: u64,
    /// 算过的、还盖着没投票的小片的窗。
    windows: VecDeque<Window>,
    /// 下一个要算的窗、下一个要投票的小片的序号（从区间开始数）。
    next_window: u64,
    next_slice: u64,
    /// 上一个投过票的小片投给了谁；还没有投过的是 `None`。
    last_label: Option<Label>,
    /// 区间在哪里结束：结束以前不知道，是 `u64::MAX`。
    end: u64,
}

impl<V: Vad, E: Embedder> Hearer<V, E> {
    /// 照 `config` 建，花名册是 `roster`。
    #[must_use]
    pub fn new(vad: V, embedder: E, config: Config, roster: Roster) -> Hearer<V, E> {
        Hearer {
            vad,
            embedder,
            config,
            roster,
            pending: Vec::new(),
            position: 0,
            preroll: VecDeque::new(),
            talk: None,
            previous: None,
            pausing: pause::Pausing::default(),
        }
    }

    /// 人声检测（回放时拿来核对它自己切的段）。
    #[must_use]
    pub fn vad(&self) -> &V {
        &self.vad
    }

    /// 花名册。
    #[must_use]
    pub fn roster(&self) -> &Roster {
        &self.roster
    }

    /// 花名册（改：登记、删改由调用者做）。
    pub fn roster_mut(&mut self) -> &mut Roster {
        &mut self.roster
    }

    /// 交给人声检测的采样一共多少个。
    #[must_use]
    pub fn position(&self) -> u64 {
        self.position
    }

    /// 库里现在攒着多少个采样（区间里的声音、往回挪起点用的那一截、不够一块的）。
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.pending.len()
            + self.preroll.len()
            + self.talk.as_ref().map_or(0, |talk| talk.audio.len())
    }

    /// 库里现在留着多少个算过声纹的窗。
    #[must_use]
    pub fn windows_held(&self) -> usize {
        self.talk.as_ref().map_or(0, |talk| talk.windows.len())
    }

    /// 把一段声音加进某个人的声纹，交回加进去没有（声纹算不出来、没有这个人的交回 `false`）。长于
    /// [`Config::embed_max`] 的只取中间那一截。这一步只提供方法，什么时候调由调用者决定。
    pub fn learn(&mut self, who: &Who, audio: &[f32]) -> bool {
        match self
            .embedder
            .embed(cut::middle(audio, self.config.embed_max))
        {
            Some(voice) => self.roster.add_voice(who, &voice),
            None => false,
        }
    }

    /// 交一些声音（16 kHz 单声道，多少都可以），交回这一次听到的。
    pub fn feed(&mut self, samples: &[f32]) -> Vec<Event> {
        let mut events = Vec::new();
        let hop = self.config.hop.max(1);
        let mut rest = samples;
        while !rest.is_empty() {
            let take = (hop - self.pending.len()).min(rest.len());
            self.pending.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            if self.pending.len() == hop {
                let block = std::mem::take(&mut self.pending);
                self.step(&block, &mut events);
                self.pending = block;
                self.pending.clear();
            }
        }
        events
    }

    /// 声音完了：还在说的那个区间就地结束，交回剩下的事件。
    pub fn finish(&mut self) -> Vec<Event> {
        let mut events = Vec::new();
        let rest = std::mem::take(&mut self.pending);
        self.position += as_u64(rest.len());
        if let Some(mut talk) = self.talk.take() {
            talk.audio.extend_from_slice(&rest);
            let end = self.position;
            self.close(&mut talk, end, &mut events);
            events.push(Event::Quiet { at: end });
        }
        self.preroll.clear();
        events
    }

    /// 一块声音：交给人声检测，看区间开始、结束，接着算窗、投票、切开。
    fn step(&mut self, block: &[f32], events: &mut Vec<Event>) {
        self.vad.accept(block);
        let length = as_u64(block.len());
        self.position += length;
        let speaking = self.vad.speaking();
        let Some(mut talk) = self.talk.take() else {
            self.preroll.extend(block);
            let keep = block.len() + self.vad.lead();
            while self.preroll.len() > keep {
                self.preroll.pop_front();
            }
            if speaking {
                let start = self.position - as_u64(self.preroll.len());
                let talk = Talk::new(start, self.preroll.drain(..).collect());
                self.talk = Some(talk);
                self.pausing = pause::Pausing::new(start, self.vad.voiced());
                self.tick(events);
                self.report_pause(events);
            }
            return;
        };
        talk.audio.extend_from_slice(block);
        if speaking {
            self.talk = Some(talk);
            self.track_voiced(length);
            self.tick(events);
            self.report_pause(events);
            return;
        }
        let lag = as_u64(self.vad.lag());
        // 不早于这个区间里报过的最后一个事件（停顿的位置由另一个检测器估，可能比这里估的结尾晚一点）。
        let end = (self.position - length)
            .saturating_sub(lag)
            .max(talk.piece_start)
            .max(self.pausing.last());
        self.close(&mut talk, end, events);
        events.push(Event::Quiet { at: end });
        // 刚说完的尾巴留作下一个区间往回挪起点用。
        let keep = block.len() + self.vad.lead();
        let from = talk.audio.len().saturating_sub(keep);
        self.preroll = talk.audio.drain(from..).collect();
    }

    /// 还在说：报开口，算到眼下能确定是人声的地方，到了最长就强制切出去。
    fn tick(&mut self, events: &mut Vec<Event>) {
        let Some(mut talk) = self.talk.take() else {
            return;
        };
        if !talk.told && self.position - talk.start >= as_u64(self.config.onset) {
            events.push(Event::Onset { at: talk.start });
            talk.told = true;
        }
        let horizon = self.position.saturating_sub(as_u64(self.vad.lag()));
        self.advance(&mut talk, horizon, events);
        // 再交一块就超过最长了：现在就切出去，一个区间（片段）不会长过 `max_talk`。
        let next_block = as_u64(self.config.hop.max(1));
        if self.position + next_block - talk.start > as_u64(self.config.max_talk) {
            let end = self.position;
            self.close(&mut talk, end, events);
            // 同一个人声区间接着说：不再报开口。
            let mut next = Talk::new(end, Vec::new());
            next.told = true;
            self.talk = Some(next);
            return;
        }
        self.talk = Some(talk);
    }
}

impl Talk {
    fn new(start: u64, audio: Vec<f32>) -> Talk {
        Talk {
            start,
            told: false,
            piece_start: start,
            audio,
            audio_start: start,
            windows: VecDeque::new(),
            next_window: 0,
            next_slice: 0,
            last_label: None,
            end: u64::MAX,
        }
    }

    /// `[from, to)` 的声音（夹在留着的范围里）。
    fn samples(&self, from: u64, to: u64) -> &[f32] {
        let end = self.audio_start + as_u64(self.audio.len());
        let from = from.clamp(self.audio_start, end);
        let to = to.clamp(from, end);
        &self.audio[index(from - self.audio_start)..index(to - self.audio_start)]
    }
}

mod cut;
mod pause;
mod tail;

#[cfg(test)]
mod tests;
