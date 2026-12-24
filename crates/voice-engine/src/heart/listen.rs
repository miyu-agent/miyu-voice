//! 听这一头：片段排队认字；认完的照片段的先后（不照认完的先后）交给「对谁说」、头脑、场控；人的控制。

use voice_floor::{Basis, Event, Input, Judged, Post, Source, To, Utterance, Verdict, Written};
use voice_hear::Confidence;

use super::{Heart, Job, push_capped};
use crate::types::label;
use crate::{Control, Entry, LINES_MAX, Line, Lost, Piece, Stale, Transcript};

/// 一段在等认字（或者认完了、在等前面的）。
#[derive(Debug)]
pub(super) struct Waiting {
    seq: u64,
    start: u64,
    end: u64,
    speaker: String,
    confidence: Confidence,
    result: Option<Result<Transcript, String>>,
}

impl Heart {
    /// 片段来了：先记下，交给认字。等着的到了上限，丢最旧的那一段并记一笔。
    ///
    /// 整段是数字静音的（每个样本都不超过 `voice_common::audio::SILENT_PEAK`：麦克风被静音、门关着时交的零）不交给认字，
    /// 当成认出来是空字，照先后和别的片段一起交出去（施工 LV-59）：里面不可能有话，识别那一头也会拒（`silent_audio`）。
    pub(super) fn piece(&mut self, piece: Piece) {
        self.next_piece += 1;
        let seq = self.next_piece;
        let silent = voice_common::audio::silent(&piece.audio);
        let waiting = Waiting {
            seq,
            start: piece.start,
            end: piece.end,
            speaker: label(piece.speaker.as_ref()),
            confidence: piece.confidence,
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

    /// 从最前面起，认完了的照先后交出去；碰到还没认完的就停。
    fn release_pieces(&mut self) {
        while self
            .pieces
            .front()
            .is_some_and(|waiting| waiting.result.is_some())
        {
            if let Some(waiting) = self.pieces.pop_front() {
                self.heard(waiting);
            }
        }
    }

    /// 一段认完了：不清楚、没有字的只记一笔；其余的交给「对谁说」判断，让头脑记下这一行，再交给场控。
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
        // 叫没叫 AI 的名字：现在按文字找（LV-2 的兜底函数），以后换成声音上的检测（不依赖认出来的字）。
        let named = voice_floor::named(&text, &self.config.names);
        let verdict = self
            .whom
            .feed(Input::Utterance(Utterance {
                speaker: waiting.speaker.clone(),
                confident: waiting.confidence == Confidence::Sure,
                start: waiting.start,
                end: waiting.end,
                text: Some(text.clone()),
                named,
                source: Source::Room,
            }))
            .unwrap_or(Verdict {
                to: To::Unsure,
                basis: Basis::Nothing,
            });
        let said = text.clone();
        let hush = self.hush_heard(&text, &waiting.speaker, waiting.confidence);
        let line = self.brain.record(&Line {
            speaker: waiting.speaker.clone(),
            start: waiting.start,
            end: waiting.end,
            text,
            to: verdict.to.clone(),
            reply: matches!(verdict.basis, Basis::Reply { .. }),
            confidence: waiting.confidence,
        });
        push_capped(
            &mut self.lines,
            (line.clone(), waiting.speaker.clone()),
            LINES_MAX,
        );
        self.log.record(&Entry::Judged {
            line: line.clone(),
            speaker: waiting.speaker.clone(),
            text: said,
            verdict: verdict.clone(),
        });
        // 这一句可能是最近 5 分钟里的第二个人声：先让场控知道是主动还是保守，再交判断（开始一轮时的当前情况要对）。
        self.watch_mode();
        if hush {
            // 口头让它停（施工 LV-47 乙）：照「让它停」，这一句不交场控判断，不为它开一轮。
            self.log.record(&Entry::HushHeard { line });
            self.brain.hushed();
            self.whom.hush();
            self.feed_floor(Event::Hush);
            return;
        }
        self.feed_floor(Event::Judged(Judged {
            speaker: waiting.speaker,
            to: verdict.to,
            line,
            end: waiting.end,
        }));
    }

    /// 这一句算不算口头让它停（施工 LV-47 乙）：是那几种说法，场控这时有没说完的（AI 在说、有留着的、排着的），说的人可以
    /// （头脑给的主人名单不空时只认名单里的、把握确定的人；空的话麦克风这一头谁说都认）。
    fn hush_heard(&self, text: &str, speaker: &str, confidence: Confidence) -> bool {
        if !crate::hush::is_hush(text) || !self.floor.unspoken() {
            return false;
        }
        let owners = self.brain.owners();
        owners.is_empty()
            || (confidence == Confidence::Sure && owners.iter().any(|owner| owner == speaker))
    }

    /// 文字参与者来了一条（施工 LV-9）：记进行号的本子（说话人是发的人），交给「对谁说」（判断念没念这一条），再交给场控。
    ///
    /// 施工 LV-70 起场控收到文字先等着，场上空了才请头脑写（`crate::Brain::invite`）；写出第一句以后报好
    /// （`crate::Handle::ready`，施工 LV-43）才开轮。
    pub(super) fn written(&mut self, written: Written) {
        push_capped(
            &mut self.lines,
            (written.id.clone(), written.from.clone()),
            LINES_MAX,
        );
        self.whom.feed(Input::Post(Post {
            from: written.from.clone(),
            text: written.text.clone(),
            at: self.now,
            id: written.id.clone(),
        }));
        self.feed_floor(Event::Written(written));
    }

    /// 台本里这一行是谁说的。
    pub(super) fn speaker_of(&self, line: &str) -> Option<String> {
        self.lines
            .iter()
            .rev()
            .find(|(id, _)| id == line)
            .map(|(_, speaker)| speaker.clone())
    }

    /// 人的控制：「对它说」的开关、「让它停」交给「对谁说」和场控。
    pub(super) fn control(&mut self, control: Control) {
        match control {
            Control::Address(on) => {
                self.whom.feed(Input::Address { on, at: self.now });
                self.feed_floor(Event::Address { on });
            }
            Control::Hush => {
                // 让它停以后说的话不算接它的话（施工 LV-69）。
                self.whom.hush();
                self.feed_floor(Event::Hush);
            }
            Control::Proactive(on) => self.feed_floor(Event::Proactive { on }),
            Control::Switch {
                plain_after,
                speak_max,
            } => {
                self.whom.switch();
                self.feed_floor(Event::Switch {
                    plain_after,
                    speak_max,
                });
            }
        }
    }
}
