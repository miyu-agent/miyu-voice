//! 说这一头：头脑的字切句、过「念得出来」、排队合成；合成好的照先后交给场控。播的那一头在 `play.rs`。
//!
//! 一轮的句子和头脑的别的事件（开始、开始用工具、工具回来、结束）排在同一条流水线上：前面的句子合成完（或者失败、被丢）
//! 以前，后面的事件不交给场控。所以头脑先说「结束了」、句子后合成完，场控也是先收到句子再收到结束。

use std::collections::VecDeque;

use voice_floor::{Event, Reason, Sentence, Start};

use super::play::{Fate, Given};
use super::{Heart, Job, push_capped};
use crate::aside;
use crate::split::Splitter;
use crate::{Clip, Entry, GIVEN_MAX, Lost, SPEECH_MAX, Stale, Thought};

/// 正在说的那一轮。
pub(super) struct Speech {
    pub(super) round: u64,
    pub(super) splitter: Splitter,
    /// 流水线：照先后排着的句子和事件。
    pub(super) items: VecDeque<Item>,
    /// 合成连着失败了几句。
    failures: u32,
    /// 连着失败到了上限：这一轮剩下的不合成。
    muted: bool,
    /// 头脑说过结束了：再来的事件都过期。
    ended: bool,
    /// 这一轮在回应谁（第 1 种开始的，回的那一行的说话人）：播完一句时告诉「对谁说」AI 刚对这个人说完。
    pub(super) to: Option<String>,
    /// 这一轮交给场控了几句（施工 LV-9：结束时一句都没交的记成「它选择不说」）。
    pub(super) given: u64,
    /// 场控把这一轮留着了（施工 LV-47）：开始新的一轮时不清掉这条流水线。
    pub(super) parked: bool,
}

/// 流水线上的一件。
pub(super) enum Item {
    Sentence(Pending),
    Mark(Event),
}

/// 流水线上的一句。
pub(super) struct Pending {
    id: u64,
    /// 头脑写的原文（「听到了哪里」、「没说出来」交给头脑的是它）。
    text: String,
    /// 念的文字（合成的、交给场控的是它）。
    said: String,
    state: State,
}

enum State {
    /// 在合成。
    Waiting,
    /// 合成好了。
    Ready(Clip),
    /// 合成失败了（已经记过、告诉过头脑）。
    Failed,
    /// 带了禁词（施工 LV-14）：不合成，作为「没有声音、时长 0」的一句交给场控，场控说播时报「停了、播了 0 毫秒」。
    Withheld,
}

impl Heart {
    /// 场控说开始一轮：上一轮流水线上剩下的告诉头脑没说出来（留着的轮的不动，施工 LV-47），新开一条流水线，再让头脑开始。
    pub(super) fn started(&mut self, start: &Start) {
        let (kept, old): (Vec<Speech>, Vec<Speech>) = std::mem::take(&mut self.speeches)
            .into_iter()
            .partition(|speech| speech.parked);
        self.speeches = kept;
        for old in old {
            let round = old.round;
            let unsaid = self.drain(old);
            self.unsaid_merged(round, unsaid);
        }
        self.given
            .retain(|given| matches!(given.fate, Fate::Queued | Fate::Playing));
        let to = if start.reason == Reason::Addressed {
            start.lines.first().and_then(|line| self.speaker_of(line))
        } else {
            None
        };
        self.speeches.push(Speech {
            round: start.round,
            splitter: Splitter::new(self.brief),
            items: VecDeque::new(),
            failures: 0,
            muted: false,
            ended: false,
            to,
            given: 0,
            parked: false,
        });
        self.brain.start(start);
    }

    /// 编号是 `round` 的那条流水线。
    pub(super) fn speech_mut(&mut self, round: u64) -> Option<&mut Speech> {
        self.speeches
            .iter_mut()
            .find(|speech| speech.round == round)
    }

    /// 场控把这一轮留着了（`parked`）或者接着说了（施工 LV-47）。
    pub(super) fn park(&mut self, round: u64, parked: bool) {
        if let Some(speech) = self.speech_mut(round) {
            speech.parked = parked;
        }
    }

    /// 头脑的事件：不属于正在说的那一轮的（被打断了、结束了、没开始过）记一笔丢掉。
    pub(super) fn thought(&mut self, thought: Thought) {
        let round = thought.round();
        // 头脑叫停（施工 LV-51）：不看流水线（留着的轮、结束了还在播的都认），交场控收住；打断交回来时告诉头脑「收住」。
        if let Thought::Stopped { .. } = thought {
            push_capped(&mut self.stopping, round, crate::STOPPED_MAX);
            self.feed_floor(Event::Cancel { round });
            return;
        }
        // 又说了一句的话怎么接、以前写的还要不要（施工 LV-83）：头脑说结束了以后也算。
        match thought {
            Thought::Took { how, .. } => {
                self.feed_floor(Event::Took { round, how });
                return;
            }
            Thought::Revised { keep, .. } => {
                self.revised(round, keep);
                self.release_speech();
                return;
            }
            _ => {}
        }
        let Some(speech) = self.speech_mut(round).filter(|speech| !speech.ended) else {
            self.log.record(&Entry::Stale { what: Stale::Brain });
            return;
        };
        match thought {
            Thought::Started { .. } => self.mark(round, Event::RoundStarted { round }),
            Thought::Text { text, .. } => {
                let sentences = speech.splitter.push(&text);
                self.sentences(round, sentences);
            }
            Thought::Next { .. } => {
                let rest = speech.splitter.finish();
                self.sentences(round, rest);
            }
            Thought::ToolStarted { .. } => {
                // 开始用工具以前的半句先交出去，用工具的时候不让它悬着。
                let rest = speech.splitter.finish();
                self.sentences(round, rest);
                self.mark(round, Event::ToolStarted { round });
            }
            Thought::ToolReturned { .. } => self.mark(round, Event::ToolReturned { round }),
            Thought::Stopped { .. } | Thought::Took { .. } | Thought::Revised { .. } => {}
            Thought::Direct { .. } => {
                // 主人直接说的轮：不受一轮最多说多久的闸管（施工 LV-23，场控那边）。
                self.feed_floor(Event::Direct { round });
            }
            Thought::Ended { .. } => {
                let rest = speech.splitter.finish();
                self.sentences(round, rest);
                self.mark(round, Event::RoundEnded { round });
                if let Some(speech) = self.speech_mut(round) {
                    speech.ended = true;
                }
            }
        }
        self.release_speech();
    }

    /// 切出来的句子：去括号里的旁白（施工 LV-21），过「念得出来」，没有可念的不合成；这一轮不合成了的告诉头脑没说出来；
    /// 其余的排上、交给合成。
    fn sentences(&mut self, round: u64, sentences: Vec<String>) {
        // 切句时认出来、没交出来的来源行（施工 LV-72）。
        let skipped = self
            .speech_mut(round)
            .map(|speech| speech.splitter.skipped())
            .unwrap_or_default();
        for chars in skipped {
            self.log.record(&Entry::Unspeakable { round, chars });
        }
        let mut unsaid = Vec::new();
        for text in sentences {
            // 原文就念不出来的（只有链接的一句，施工 LV-63）先认出来：不然链接的「(网址)」会被当成括号旁白去掉，剩下链接的字。
            if (self.speakable)(&text).is_none() {
                let chars = text.chars().count();
                self.log.record(&Entry::Unspeakable { round, chars });
                continue;
            }
            // 括号里的旁白不念（施工 LV-21）：先去括号，再过「念得出来」和禁词；去掉以后没有要念的字了，整句不交出去。
            let text = match aside::strip(&text) {
                None => text,
                Some(rest) if aside::has_words(&rest) => rest,
                Some(_) => {
                    let chars = text.chars().count();
                    self.log.record(&Entry::Aside { round, chars });
                    continue;
                }
            };
            let said = (self.speakable)(&text)
                .map(|said| said.trim().to_string())
                .filter(|said| !said.is_empty());
            let Some(said) = said else {
                let chars = text.chars().count();
                self.log.record(&Entry::Unspeakable { round, chars });
                continue;
            };
            self.make_room(round);
            let Some(speech) = self
                .speeches
                .iter_mut()
                .find(|speech| speech.round == round && !speech.muted)
            else {
                unsaid.push(text);
                continue;
            };
            self.next_sentence += 1;
            let id = self.next_sentence;
            // 念之前的禁词（施工 LV-14）：原文和念的字，任何一个带了就不合成。
            let banned = self.banned.hit(&text).or_else(|| self.banned.hit(&said));
            speech.items.push_back(Item::Sentence(Pending {
                id,
                text,
                said: said.clone(),
                state: if banned.is_some() {
                    State::Withheld
                } else {
                    State::Waiting
                },
            }));
            match banned {
                Some(word) => self.log.record(&Entry::Withheld { round, id, word }),
                None => self.jobs.push(Job::Synthesize {
                    round,
                    id,
                    text: said,
                }),
            }
        }
        if !unsaid.is_empty() {
            self.brain.unsaid(round, &unsaid);
        }
    }

    /// 声音已经有了的一句（施工 LV-12）：先把切句攒着的半句交出去，再排在流水线最后，不交给合成；不属于正在说、还没说完的
    /// 那一轮的不播，记一笔，文字不空的告诉头脑没说出来。
    pub(super) fn voiced(&mut self, round: u64, text: String, clip: Clip) {
        let Some(speech) = self.speech_mut(round).filter(|speech| !speech.ended) else {
            self.log.record(&Entry::Stale { what: Stale::Voice });
            if !text.trim().is_empty() {
                self.brain.unsaid(round, &[text]);
            }
            return;
        };
        let rest = speech.splitter.finish();
        self.sentences(round, rest);
        self.make_room(round);
        let Some(speech) = self
            .speeches
            .iter_mut()
            .find(|speech| speech.round == round)
        else {
            return;
        };
        self.next_sentence += 1;
        let id = self.next_sentence;
        // 朗读工具交来的那一句，文字带了禁词也不播（施工 LV-14）。
        let banned = self.banned.hit(&text);
        speech.items.push_back(Item::Sentence(Pending {
            id,
            text: text.clone(),
            said: text,
            state: if banned.is_some() {
                State::Withheld
            } else {
                State::Ready(clip)
            },
        }));
        if let Some(word) = banned {
            self.log.record(&Entry::Withheld { round, id, word });
        }
        self.release_speech();
    }

    /// 头脑的别的事件排上这一轮的流水线。
    fn mark(&mut self, round: u64, event: Event) {
        self.make_room(round);
        if let Some(speech) = self.speech_mut(round) {
            speech.items.push_back(Item::Mark(event));
        }
    }

    /// 这一轮的流水线满了：丢最旧的一句（记一笔，告诉头脑没说出来），让后面的事件能交出去。
    fn make_room(&mut self, round: u64) {
        while let Some(speech) = self.speech_mut(round) {
            if speech.items.len() < SPEECH_MAX {
                return;
            }
            let round = speech.round;
            let oldest = speech
                .items
                .iter()
                .position(|item| matches!(item, Item::Sentence(_)));
            match oldest.and_then(|index| speech.items.remove(index)) {
                Some(Item::Sentence(pending)) => {
                    if !matches!(pending.state, State::Failed) {
                        self.brain.unsaid(round, &[pending.text]);
                    }
                    self.lost(Lost::Sentence, 1);
                }
                _ => {
                    if let Some(Item::Mark(event)) = speech.items.pop_front() {
                        self.feed_floor(event);
                    }
                }
            }
            self.release_speech();
        }
    }

    /// 合成好了一句（或者失败了）。不在流水线上的（这一轮被打断了、这一句被丢了）记一笔丢掉。
    pub(super) fn synthesized(&mut self, round: u64, id: u64, result: Result<Clip, String>) {
        let limit = self.config.failures_max.max(1);
        let Some(speech) = self.speech_mut(round) else {
            self.log.record(&Entry::Stale {
                what: Stale::Synthesized,
            });
            return;
        };
        let Some(pending) = speech.items.iter_mut().find_map(|item| match item {
            Item::Sentence(pending)
                if pending.id == id && matches!(pending.state, State::Waiting) =>
            {
                Some(pending)
            }
            _ => None,
        }) else {
            self.log.record(&Entry::Stale {
                what: Stale::Synthesized,
            });
            return;
        };
        match result {
            Ok(clip) => {
                pending.state = State::Ready(clip);
                speech.failures = 0;
            }
            Err(error) => {
                pending.state = State::Failed;
                let text = pending.text.clone();
                speech.failures += 1;
                let mute = speech.failures >= limit && !speech.muted;
                self.log.record(&Entry::SynthFailed { round, id, error });
                self.brain.unsaid(round, &[text]);
                if mute {
                    self.mute(round);
                }
            }
        }
        self.release_speech();
    }

    /// 合成连着失败到了上限：这一轮剩下的不合成，告诉头脑没说出来，等这一轮结束。
    fn mute(&mut self, round: u64) {
        let Some(speech) = self.speech_mut(round) else {
            return;
        };
        speech.muted = true;
        let mut unsaid = Vec::new();
        speech.items.retain(|item| match item {
            Item::Sentence(pending) if matches!(pending.state, State::Waiting) => {
                unsaid.push(pending.text.clone());
                false
            }
            _ => true,
        });
        self.log.record(&Entry::Muted { round });
        self.jobs.push(Job::Forget { round });
        if !unsaid.is_empty() {
            self.brain.unsaid(round, &unsaid);
        }
    }

    /// 并进来的话有了下文（施工 LV-83）：听过它又写了新的，场控扣着的、流水线上的、没切完的半句都不要，合成一条告诉头脑没说
    /// 出来；不会再写了的照常播。场控没扣着（已经出声）的不管。
    fn revised(&mut self, round: u64, keep: bool) {
        if !self.floor.waits(round) {
            return;
        }
        let mut unsaid = Vec::new();
        if !keep && let Some(speech) = self.speech_mut(round) {
            let rest = speech.splitter.finish();
            speech.splitter.skipped();
            let (old, marks) = std::mem::take(&mut speech.items)
                .into_iter()
                .partition(|item| matches!(item, Item::Sentence(_)));
            speech.items = marks;
            unsaid = self.unsaid_items(round, old);
            unsaid.extend(rest.into_iter().map(|text| (u64::MAX, text)));
            for given in &mut self.given {
                if given.round == round && given.fate == Fate::Queued {
                    given.fate = Fate::Gone;
                    (given.clip, given.spare) = (None, None);
                    unsaid.push((given.id, given.text.clone()));
                }
            }
        }
        self.feed_floor(Event::Revise { round, keep });
        self.unsaid_merged(round, unsaid);
    }

    /// 每条流水线从最前面起，合成好了的句子和事件照先后交给场控；碰到还在合成的就停（施工 LV-47：几条各管各的）。
    fn release_speech(&mut self) {
        let rounds: Vec<u64> = self.speeches.iter().map(|speech| speech.round).collect();
        for round in rounds {
            self.release_round(round);
        }
    }

    /// 一条流水线照先后交给场控。交的时候场控可能开了新的一轮、清掉了这条，每次都照编号重新找。
    fn release_round(&mut self, round: u64) {
        loop {
            let Some(speech) = self.speech_mut(round) else {
                return;
            };
            if matches!(
                speech.items.front(),
                None | Some(Item::Sentence(Pending {
                    state: State::Waiting,
                    ..
                }))
            ) {
                return;
            }
            match speech.items.pop_front() {
                Some(Item::Mark(event)) => self.feed_floor(event),
                Some(Item::Sentence(Pending {
                    id,
                    text,
                    said,
                    state: state @ (State::Ready(_) | State::Withheld),
                })) => {
                    if let Some(speech) = self.speech_mut(round) {
                        speech.given += 1;
                    }
                    let (clip, withheld) = match state {
                        State::Ready(clip) => (Some(clip), false),
                        _ => (None, true),
                    };
                    let duration = clip.as_ref().map_or(0, |clip| clip.duration);
                    let given = Given {
                        id,
                        round,
                        text,
                        said: said.clone(),
                        duration,
                        clip,
                        spare: None,
                        fate: Fate::Queued,
                        withheld,
                    };
                    push_capped(&mut self.given, given, GIVEN_MAX);
                    self.feed_floor(Event::Sentence(Sentence {
                        round,
                        id,
                        text: said,
                        duration,
                    }));
                }
                _ => {}
            }
        }
    }

    /// 一条流水线不要了：还没交给场控的句子的编号和原文（照先后）；还有在合成的，让合成的那一头丢掉这一轮排着的。
    pub(super) fn drain(&mut self, speech: Speech) -> Vec<(u64, String)> {
        self.unsaid_items(speech.round, speech.items)
    }

    fn unsaid_items(&mut self, round: u64, items: VecDeque<Item>) -> Vec<(u64, String)> {
        let mut forget = false;
        let mut unsaid = Vec::new();
        for item in items {
            if let Item::Sentence(pending) = item {
                match pending.state {
                    State::Waiting => {
                        forget = true;
                        unsaid.push((pending.id, pending.text));
                    }
                    State::Ready(_) | State::Withheld => unsaid.push((pending.id, pending.text)),
                    State::Failed => {}
                }
            }
        }
        if forget {
            self.jobs.push(Job::Forget { round });
        }
        unsaid
    }
}
