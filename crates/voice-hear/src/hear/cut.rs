//! 区间里面：算窗、小片投票、在换人的地方切开、给切出来的片段认人。

use super::tail::Tail;
use super::{Hearer, Talk};
use crate::roster::Who;
use crate::tally::{Window, as_u64, index, quietest, vote};
use crate::{Confidence, Embedder, Event, Piece, Vad};

impl<V: Vad, E: Embedder> Hearer<V, E> {
    /// 把结束位置不超过 `horizon` 的窗都算上，盖着它们的小片投票、换人就切。
    pub(super) fn advance(&mut self, talk: &mut Talk, horizon: u64, events: &mut Vec<Event>) {
        let (window, step) = (as_u64(self.config.window), as_u64(self.config.step.max(1)));
        loop {
            let start = talk.start + talk.next_window * step;
            let end = start + window;
            if end > horizon {
                break;
            }
            let voice = self.embedder.embed(talk.samples(start, end));
            talk.windows.push_back(Window { start, end, voice });
            talk.next_window += 1;
            // 以后的窗都从这个小片的开头以后起，盖不住它了：可以投票了。
            while talk.next_slice < talk.next_window {
                let from = talk.start + talk.next_slice * step;
                self.settle(talk, from, from + step, events);
                talk.next_slice += 1;
            }
        }
    }

    /// `[from, to)` 这个小片投票；和上一个小片投的人不同，就在 `from` 附近切开。
    fn settle(&mut self, talk: &mut Talk, from: u64, to: u64, events: &mut Vec<Event>) {
        let maybe = self.config.maybe;
        if let Some(label) = vote(&talk.windows, from, to, &self.roster, maybe) {
            if talk.last_label.is_some_and(|last| last != label) {
                let search = as_u64(self.config.cut_search);
                let low = talk.piece_start + as_u64(self.config.hop.max(1));
                let high = (talk.audio_start + as_u64(talk.audio.len())).min(talk.end);
                if low < high {
                    let at = quietest(
                        &talk.audio,
                        talk.audio_start,
                        from,
                        search,
                        (low, high),
                        as_u64(self.config.energy_frame),
                    );
                    self.emit(talk, at, events);
                }
            }
            talk.last_label = Some(label);
        }
        // 结束得不比这个小片晚的窗再也盖不住还没投票的小片了。
        while talk.windows.front().is_some_and(|window| window.end <= to) {
            talk.windows.pop_front();
        }
    }

    /// 区间在 `end` 结束（或者到了最长被强制切出去）：剩下的窗、小片都算完，最后一段交出去。
    pub(super) fn close(&mut self, talk: &mut Talk, end: u64, events: &mut Vec<Event>) {
        let (window, step) = (as_u64(self.config.window), as_u64(self.config.step.max(1)));
        let length = end.saturating_sub(talk.start);
        // 切点不越过结尾：结尾后面留着的是人声检测还没报「不说了」时多收的静音。
        talk.end = end;
        if length >= window {
            self.advance(talk, end, events);
            // 最后一个窗贴着区间的结尾放，盖住尾巴上不够一个步长的那几片。
            if talk.windows.back().is_none_or(|last| last.end < end) {
                let start = end - window;
                let voice = self.embedder.embed(talk.samples(start, end));
                talk.windows.push_back(Window { start, end, voice });
            }
            let whole = length / step;
            let spare = length % step;
            let mut slice = talk.next_slice;
            while slice < whole {
                let from = talk.start + slice * step;
                // 尾巴不到半个步长的并进最后一个小片。
                let to = if slice + 1 == whole && spare < step / 2 {
                    end
                } else {
                    from + step
                };
                self.settle(talk, from, to, events);
                slice += 1;
            }
            if spare >= step / 2 && spare > 0 {
                self.settle(talk, talk.start + whole * step, end, events);
            }
            talk.next_slice = slice;
        }
        if end > talk.piece_start {
            self.emit(talk, end, events);
        }
        talk.windows.clear();
    }

    /// 把 `[piece_start, at)` 当成一个片段交出去。
    fn emit(&mut self, talk: &mut Talk, at: u64, events: &mut Vec<Event>) {
        let start = talk.piece_start;
        if at <= start {
            return;
        }
        let mut audio = talk.samples(start, at).to_vec();
        match self.tail(&audio) {
            Tail::Cut(offset) => {
                let rest = audio.split_off(offset);
                let middle = start + as_u64(offset);
                let head = self.judge(start, middle, audio);
                self.deliver(head, events);
                let mut tail = self.judge(middle, at, rest);
                tail.tail = true;
                self.deliver(tail, events);
            }
            Tail::Keep(voice) => {
                let piece = self.recognize(start, at, audio, voice);
                self.deliver(piece, events);
            }
            Tail::None => {
                let piece = self.judge(start, at, audio);
                self.deliver(piece, events);
            }
        }
        talk.piece_start = at;
        // 往后的窗最早从「下一个要算的窗的开头往前一个窗长」起（区间结束时贴着结尾放的那个窗），比它早、比片段开头早的
        // 声音都用不着了。
        let next_window = talk.start + talk.next_window * as_u64(self.config.step.max(1));
        let keep_from = at
            .min(next_window.saturating_sub(as_u64(self.config.window)))
            .max(talk.audio_start);
        let drop = index(keep_from - talk.audio_start).min(talk.audio.len());
        talk.audio.drain(..drop);
        talk.audio_start += as_u64(drop);
    }

    /// 交出一个片段：记下它在哪里结束、是谁说的（太短的片段沿用它）。
    fn deliver(&mut self, piece: Piece, events: &mut Vec<Event>) {
        self.previous = Some((piece.end, piece.speaker.clone()));
        events.push(Event::Piece(piece));
    }

    /// 认出一个片段是谁说的：不太短的先算声纹。
    fn judge(&mut self, start: u64, end: u64, audio: Vec<f32>) -> Piece {
        let voice = if audio.len() < self.config.too_short {
            None
        } else {
            self.embedder.embed(middle(&audio, self.config.embed_max))
        };
        self.recognize(start, end, audio, voice)
    }

    /// 拿算好的声纹（长于 [`crate::Config::embed_max`] 的取中间那一截算的；算不出来的是 `None`）认出一个片段是谁说的。
    fn recognize(
        &mut self,
        start: u64,
        end: u64,
        audio: Vec<f32>,
        voice: Option<Vec<f32>>,
    ) -> Piece {
        let mut piece = Piece {
            start,
            end,
            audio,
            speaker: None,
            confidence: Confidence::Unsure,
            similarity: None,
            runner_up: None,
            new_speaker: false,
            tail: false,
        };
        let length = piece.audio.len();
        if length < self.config.too_short {
            // 太短不提取声纹：紧跟在上一个片段后面的沿用它的说话人。
            if let Some((previous_end, Some(who))) = &self.previous
                && start.saturating_sub(*previous_end) < as_u64(self.config.follow_gap)
            {
                piece.speaker = Some(who.clone());
                piece.confidence = Confidence::Likely;
                self.roster.touch(who);
            }
            return piece;
        }
        let Some(voice) = voice else {
            return piece;
        };
        let ranking = self.roster.rank(&voice);
        piece.similarity = ranking.map(|ranking| ranking.score);
        piece.runner_up = ranking.and_then(|ranking| ranking.runner_up);
        match ranking {
            Some(ranking) if ranking.score >= self.config.maybe => {
                let ahead = ranking
                    .runner_up
                    .is_none_or(|second| ranking.score - second >= self.config.margin);
                let sure = ranking.score >= self.config.sure && ahead;
                let who = self.roster.people()[ranking.best].who.clone();
                if sure && matches!(who, Who::Auto(_)) && length >= self.config.learn {
                    self.roster.add_voice(&who, &voice);
                }
                self.roster.touch(&who);
                piece.speaker = Some(who);
                piece.confidence = if sure {
                    Confidence::Sure
                } else {
                    Confidence::Likely
                };
            }
            _ if length >= self.config.new_speaker => {
                if let Some(who) = self.roster.open(&voice, self.config.auto_max) {
                    piece.speaker = Some(who);
                    piece.confidence = Confidence::Sure;
                    piece.new_speaker = true;
                }
            }
            _ => {}
        }
        piece
    }
}

/// 最多 `limit` 个采样：长了取中间那一截。
pub(super) fn middle(audio: &[f32], limit: usize) -> &[f32] {
    if audio.len() <= limit || limit == 0 {
        return audio;
    }
    let from = (audio.len() - limit) / 2;
    &audio[from..from + limit]
}
