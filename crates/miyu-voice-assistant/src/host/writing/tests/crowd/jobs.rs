//! 「挤着来」的世界里两头各做一件：引擎派出来的活（认字、合成、播放），调核心的那一头排着的事（换成在写的回答认得的）。

use voice_engine::{Clip, Job, Msg, Spoken, Transcript};
use voice_floor::Reason;

use super::fakes::{Ev, Order};
use super::world::World;
use crate::host::desk::brain::text_seqs;
use crate::host::writing::{In, Over};

impl World {
    pub(super) fn job(&mut self, job: Job) {
        match job {
            Job::Recognize { piece, .. } => {
                self.recognizing.insert(piece, self.piece_end);
                let text = match self.rng.range(0, 99) {
                    0..=24 => "小满，你怎么看",
                    25..=59 => "今天先到这里",
                    60..=97 => "我们再试一次",
                    _ => "停一下",
                };
                let result = Ok(Transcript {
                    text: text.to_string(),
                    clear: true,
                });
                let at = self.now + self.rng.range(200, 2_500);
                self.at(at, Ev::Heart(Msg::Transcribed { piece, result }));
            }
            Job::Synthesize { round, id, text } => {
                let result = Ok(Clip {
                    audio: vec![1],
                    duration: 150 * u64::try_from(text.chars().count()).unwrap_or(1),
                });
                self.sentence_round.insert(id, round);
                let at = self.now + self.rng.range(30, 700);
                self.at(at, Ev::Heart(Msg::Synthesized { round, id, result }));
            }
            Job::Play { id, clip, .. } => {
                let round = self.sentence_round.get(&id).copied().unwrap_or_default();
                self.playing = Some((id, round));
                println!("{} PLAY {id} of {round}", self.now);
                self.at(self.now, Ev::Heart(Msg::Mouth(Spoken::Started { id })));
                let end = self.now + clip.duration;
                self.at(end, Ev::Heart(Msg::Mouth(Spoken::Ended { id })));
            }
            Job::Forget { .. } | Job::EndUtterance => {}
        }
    }

    /// 调核心的那一头做一件（`desk/rounds.rs` 同样的换法）。
    pub(super) fn desk(&mut self) {
        let Some(order) = self.desk.pop_front() else {
            return;
        };
        let input = match order {
            Order::Start(start) => {
                let direct = start.reason == Reason::Addressed && self.rng.chance(70);
                let seqs = match start.reason {
                    Reason::Addressed | Reason::Unsure | Reason::CutOff => {
                        self.speech.seqs(&start.lines)
                    }
                    _ => Vec::new(),
                };
                In::Start {
                    round: start.round,
                    reason: start.reason,
                    lines: start.lines,
                    seqs,
                    direct,
                }
            }
            Order::Merge {
                round,
                lines,
                quiet,
            } => {
                self.speech_merge(round, quiet);
                In::Merge {
                    round,
                    seqs: self.speech.seqs(&lines),
                    direct: false,
                    quiet,
                }
            }
            Order::Record(_) => return,
            Order::Interrupt(round, heard) => In::Over {
                round,
                how: Over::Interrupted { heard },
            },
            Order::Cancel(round) => {
                self.cancelled.insert(round);
                return;
            }
            Order::Unsaid(round, texts) => In::Unsaid { round, texts },
            Order::Over(round, cut) => {
                let how = if self.cancelled.remove(&round) {
                    Over::Cancelled
                } else if cut {
                    return;
                } else {
                    Over::Ended
                };
                In::Over { round, how }
            }
            Order::Invite(ids) => In::Invite { ids },
            Order::Recall(id) => {
                let first = text_seqs(std::slice::from_ref(&id));
                let open = self.rounds.values().next_back();
                self.recalls_of_open_rounds += usize::from(open.is_some_and(|(reason, seqs)| {
                    *reason == Reason::Plain && seqs.first() == first.first()
                }));
                In::Recall { id }
            }
            Order::Late(ids) => In::Late { ids },
            Order::Hushed => In::Hush,
        };
        self.feed(input);
    }
}
