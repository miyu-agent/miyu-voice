//! 听这一头：人声的起止；片段排队认字，认完的照片段的先后（不照认完的先后）交给头脑、「什么时候说」；文字、人的控制。

use voice_hear::Confidence;
use voice_turn::{Event, State};

use super::{Heart, Job, push_capped};
use crate::types::label;
use crate::{Control, Entry, Line, Lost, Piece, Stale, Transcript, Written, hush, sound};

/// 正在听的一个人声区间：从有人开口到静够了。当中停一下又接着说的，算另一段人声。
#[derive(Debug)]
pub(super) struct Talk {
    voice: u64,
    /// 区间从什么时候开始。
    since: u64,
    /// 停了一下，还没有接着说。
    paused: bool,
    /// 开口的时候它在想、在说、在做。
    busy: bool,
}

/// 一段在等认字（或者认完了、在等前面的）。
#[derive(Debug)]
pub(super) struct Waiting {
    seq: u64,
    start: u64,
    end: u64,
    speaker: String,
    confidence: Confidence,
    /// 见 [`Talk::busy`]。
    busy: bool,
    result: Option<Result<Transcript, String>>,
}

impl Heart {
    fn next_voice(&mut self) -> u64 {
        self.voices += 1;
        self.voices
    }

    fn is_busy(&self) -> bool {
        self.turn.state() != State::Listen
    }

    /// 有人开口了。
    pub(super) fn onset(&mut self, at: u64) {
        // 上一个区间没有报结束：当它现在结束，不然一直算有人在说话。
        self.quiet(at);
        let voice = self.next_voice();
        self.talk = Some(Talk {
            voice,
            since: at,
            paused: false,
            busy: self.is_busy(),
        });
        self.feed(Event::Voice { voice });
    }

    /// 停了一下。
    pub(super) fn pause(&mut self) {
        if let Some(talk) = self.talk.as_mut().filter(|talk| !talk.paused) {
            talk.paused = true;
            let voice = talk.voice;
            self.feed(Event::Hush { voice });
        }
    }

    /// 接着说了：先报新的一段，再说前一段没有字（它的字和后面的一起认），当中不会漏出一个「没有人在说话」。
    pub(super) fn resume(&mut self) {
        let new = self.next_voice();
        if let Some(talk) = self.talk.as_mut().filter(|talk| talk.paused) {
            talk.paused = false;
            let old = std::mem::replace(&mut talk.voice, new);
            self.feed(Event::Voice { voice: new });
            self.feed(Event::Unheard { voice: old });
        }
    }

    /// 区间结束了：它的片段都已经来了，认完最后一个才算这段人声有结果。
    pub(super) fn quiet(&mut self, at: u64) {
        self.pause();
        self.lasts(at);
        if let Some(talk) = self.talk.take() {
            self.ending.push_back((self.next_piece, talk.voice));
            self.release_pieces();
        }
    }

    /// 人声到 `at` 还没有断：是最长的就记一笔。
    fn lasts(&mut self, at: u64) {
        let since = self.talk.as_ref().map_or(at, |talk| talk.since);
        let ms = at.saturating_sub(since);
        if ms > self.longest {
            self.longest = ms;
            self.log.record(&Entry::Longest { ms });
        }
    }

    /// 片段来了：先记下，交给认字。等着的到了上限，丢最旧的那一段并记一笔。
    ///
    /// 整段是数字静音的（每个样本都不超过 `voice_common::audio::SILENT_PEAK`：麦克风被静音、门关着时交的零）不交给认字，
    /// 当成认出来是空字，照先后和别的片段一起交出去（施工 LV-59）：里面不可能有话，识别那一头也会拒（`silent_audio`）。
    pub(super) fn piece(&mut self, piece: Piece) {
        self.lasts(piece.end);
        self.next_piece += 1;
        let seq = self.next_piece;
        let silent = voice_common::audio::silent(&piece.audio);
        let waiting = Waiting {
            seq,
            start: piece.start,
            end: piece.end,
            speaker: label(piece.speaker.as_ref()),
            confidence: piece.confidence,
            // 太短的一声没有报开口，照现在的算。
            busy: self
                .talk
                .as_ref()
                .map_or_else(|| self.is_busy(), |talk| talk.busy),
            result: silent.then(|| {
                Ok(Transcript {
                    text: String::new(),
                    clear: true,
                })
            }),
        };
        let dropped = push_capped(&mut self.pieces, waiting, self.config.pieces_max);
        self.lost(Lost::Piece, dropped);
        if !silent {
            self.jobs.push(Job::Recognize {
                piece: seq,
                audio: piece.audio,
            });
        }
        // 丢掉的是最前面的：后面认完了的可能可以交了。
        self.release_pieces();
    }

    /// 认出来的字回来了。不是在等的那一段（丢了的、认过的）记一笔丢掉。
    pub(super) fn transcribed(&mut self, seq: u64, result: Result<Transcript, String>) {
        let Some(waiting) = self
            .pieces
            .iter_mut()
            .find(|waiting| waiting.seq == seq && waiting.result.is_none())
        else {
            self.log.record(&Entry::Stale {
                what: Stale::Transcript,
            });
            return;
        };
        waiting.result = Some(result);
        self.release_pieces();
    }

    /// 从最前面起，认完了的照先后交出去；碰到还没认完的就停。一段人声的片段都交完了，报它有结果了。
    fn release_pieces(&mut self) {
        loop {
            let next = self.pieces.front().map(|waiting| waiting.seq);
            let known = |(last, _): &mut (u64, u64)| next.is_none_or(|seq| seq > *last);
            if let Some((_, voice)) = self.ending.pop_front_if(known) {
                self.feed(Event::Unheard { voice });
            } else if let Some(waiting) = self.pieces.pop_front_if(|one| one.result.is_some()) {
                self.heard(waiting);
            } else {
                return;
            }
        }
    }

    /// 一段认完了：不清楚、没有字的只记一笔；其余的让头脑记下这一行，再交给「什么时候说」。
    fn heard(&mut self, waiting: Waiting) {
        let piece = waiting.seq;
        let text = match waiting.result {
            Some(Ok(transcript)) if transcript.clear && !transcript.text.trim().is_empty() => {
                transcript.text.trim().to_string()
            }
            Some(Err(error)) => {
                self.log.record(&Entry::Unheard { piece, error });
                return;
            }
            _ => {
                self.log.record(&Entry::Unclear { piece });
                return;
            }
        };
        let owners = self.brain.owners();
        let sure = waiting.confidence == Confidence::Sure;
        let owner = owners
            .as_ref()
            .is_none_or(|owners| sure && owners.contains(&waiting.speaker));
        // 一个主人都没有登记的，谁让它停都算。
        let may_stop = owner || owners.is_some_and(|owners| owners.is_empty());
        let named = sound::named(&text, &self.config.names);
        let pressed = self.pressed.take_if(|at| waiting.end > *at).is_some();
        let line = self.brain.record(&Line {
            speaker: waiting.speaker.clone(),
            start: waiting.start,
            end: waiting.end,
            text: text.clone(),
            owner,
            named,
            pressed,
            confidence: waiting.confidence,
        });
        let stop = waiting.busy && may_stop && hush::is_hush(&text);
        self.log.record(&Entry::Judged {
            line,
            speaker: waiting.speaker,
            text: text.clone(),
            named,
            pressed,
        });
        // 按了「对它说」以后的第一句，和叫了名字一样是对它说的。
        self.words(line, &text, owner, named || pressed, stop);
    }

    /// 说的和手上这一轮要回的某条弹幕是不是同一件事（规则 2）。
    fn is_same(&self, text: &str) -> bool {
        let said = sound::topics(text);
        let of = self.hand.iter().flat_map(|hand| &hand.items);
        let mut its = of.filter_map(|item| self.chats.iter().find(|(id, _)| id == item));
        its.any(|(_, topics)| !topics.is_disjoint(&said))
    }

    /// 人说了一句话。不带人声的编号：一段人声里可能切出几句，都认完了另报。
    fn words(&mut self, id: u64, text: &str, owner: bool, named: bool, stop: bool) {
        let same = self.is_same(text);
        if stop {
            // 口头让它停（施工 LV-47 乙）：照「让它停」，不为它开一轮。
            self.log.record(&Entry::HushHeard { line: id });
            self.pressed = None;
            self.unblock();
        } else if self.turn.state() == State::Work {
            // 手上的活不停，写好没念的作废：听到这句话以前写的，不再念。
            self.scrap();
        }
        self.feed(Event::Heard {
            voice: 0,
            id,
            owner,
            named,
            same,
            stop,
        });
    }

    /// 文字参与者来了一条（施工 LV-9）。
    pub(super) fn written(&mut self, written: Written) {
        match written {
            Written::Chat { id, text } => {
                self.chats.push((id, sound::topics(&text)));
                self.feed(Event::Text { id });
            }
            Written::Paid { id, names } => {
                let sounds = |name: String| (sound::sounds(&name), name);
                let mut names: Vec<(String, String)> = names.into_iter().map(sounds).collect();
                // 全是标点、表情符号的念不出来，和哪一句都对得上。
                names.retain(|(sound, _)| !sound.is_empty());
                let sounds = names.iter().map(|(sound, _)| sound.clone()).collect();
                self.owed.push((id, names));
                self.feed(Event::Paid { id, names: sounds });
            }
            Written::Owner { id, text } => {
                let named = sound::named(&text, &self.config.names);
                let stop = self.is_busy() && hush::is_hush(&text);
                self.words(id, &text, true, named, stop);
            }
        }
    }

    /// 人的控制。
    pub(super) fn control(&mut self, control: Control) {
        self.pressed = (control == Control::Talk(true)).then_some(self.now);
        match control {
            Control::Talk(true) => self.feed(Event::Talk),
            Control::Talk(false) => {}
            Control::Stop => {
                self.unblock();
                self.feed(Event::Stop);
            }
            Control::Scene => {
                self.unblock();
                self.feed(Event::Scene);
            }
        }
    }
}
