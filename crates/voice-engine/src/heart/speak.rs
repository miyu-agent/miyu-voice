//! 说这一头：头脑的字切句、过「念得出来」、排队合成；合成好的照先后报给「什么时候说」。播的那一头在 `play.rs`。
//!
//! 一轮的句子和它的结束排在同一条流水线上：前面的句子合成好（或者失败、作废）以前，不报它结束。外面开的一轮另有一条，前一轮
//! 写好的都合成完了才报它开始。

use std::collections::VecDeque;

use voice_turn::{Event, Step};

use super::play::{Given, Unsaid};
use super::{Heart, Job};
use crate::split::Splitter;
use crate::{Clip, Entry, GIVEN_MAX, Lost, RoundState, SPEECH_MAX, Stale, Thought, aside, sound};

/// 一轮的流水线。
pub(super) struct Speech {
    round: u64,
    splitter: Splitter,
    items: VecDeque<Item>,
    /// 写过要念的句子，不管念没念成。
    wrote: bool,
    /// 有没有合成出来过一句；都还没有结果的是空的。
    made: Option<bool>,
    /// 合成连着失败了几句。到了上限，这一轮剩下的都不合成。
    failures: u32,
    /// 头脑说过结束了：再来的字都过期。
    ended: bool,
}

/// 流水线上的一件。
enum Item {
    Sentence(Pending),
    /// 照先后报的一件事：外面开的一轮开始了，和它开始以前来的。
    Event(Event),
    /// 这一轮的结束，总在最后。
    End(Step),
}

/// 流水线上的一句。
struct Pending {
    id: u64,
    /// 头脑写的原文（字幕、告诉头脑没念的是它）。
    text: String,
    /// 念的文字（合成的、照着找名字的是它）。
    said: String,
    /// 还在合成的没有。
    clip: Option<Clip>,
}

impl Speech {
    pub(super) fn new(round: u64, brief: bool) -> Speech {
        Speech {
            round,
            splitter: Splitter::new(brief),
            items: VecDeque::new(),
            wrote: false,
            made: None,
            failures: 0,
            ended: false,
        }
    }

    pub(super) fn waiting(&self) -> usize {
        self.items.len()
    }

    pub(super) fn split(&self) -> usize {
        self.splitter.held()
    }

    /// 外面开的，还没有报它开始。
    fn is_blocked(&self) -> bool {
        matches!(self.items.front(), Some(Item::Event(_)))
    }
}

impl Heart {
    fn speech_mut(&mut self, round: u64) -> Option<&mut Speech> {
        self.speeches.iter_mut().find(|one| one.round == round)
    }

    /// 头脑报的一轮的事：不是手上那一轮的字、结束（作废了、结束过了）记一笔丢掉。
    pub(super) fn thought(&mut self, thought: Thought) {
        match thought {
            Thought::Foreign { round, id, owner } => {
                let mut speech = Speech::new(round, self.brief);
                let event = Event::Foreign { round, id, owner };
                speech.items.push_back(Item::Event(event));
                self.speeches.push(speech);
            }
            Thought::Text { round, text } => self.write(round, |splitter| splitter.push(&text)),
            Thought::Next { round } => self.write(round, Splitter::finish),
            Thought::Working { round } => {
                // 开始用工具以前的半句先交出去，用工具的时候不让它悬着。
                self.write(round, Splitter::finish);
                self.report(round, Step::Working);
            }
            Thought::Joined { round, id, joined } => {
                if !joined && self.speech_mut(round).is_some() {
                    // 它已经写完了，写的都没有听到这句话：还没合成好的不念了。
                    self.write_out(round);
                    self.scrap();
                }
                self.report(round, Step::Joined { id, joined });
            }
            Thought::Silent { round } => self.end(round, Step::Silent),
            Thought::Ended { round } => self.end(round, Step::Ended),
            Thought::Failed { round } => self.end(round, Step::Failed),
            Thought::Stopped { round } => {
                let known = self.hand.as_ref().is_some_and(|hand| hand.round == round);
                if known || self.speech_mut(round).is_some() {
                    self.unblock();
                    self.later.push_back(Event::Stop);
                } else {
                    self.stale(Stale::Brain);
                }
            }
        }
    }

    fn stale(&mut self, what: Stale) {
        self.log.record(&Entry::Stale { what });
    }

    /// 当场报这一轮的一件事，不等它写的句子；还没有报它开始的，排在开始后面。
    fn report(&mut self, round: u64, step: Step) {
        let event = Event::Round { round, step };
        match self.speech_mut(round).filter(|speech| speech.is_blocked()) {
            Some(speech) => speech.items.push_back(Item::Event(event)),
            None => self.later.push_back(event),
        }
    }

    /// 这一轮又写了点字，`split` 切出要念的句子。
    fn write(&mut self, round: u64, split: impl FnOnce(&mut Splitter) -> Vec<String>) {
        if let Some(speech) = self.speech_mut(round).filter(|speech| !speech.ended) {
            let sentences = split(&mut speech.splitter);
            self.sentences(round, sentences);
        } else {
            self.stale(Stale::Brain);
        }
    }

    /// 切句攒着的半句交出去；说过结束了的已经交过。
    fn write_out(&mut self, round: u64) {
        if self.speech_mut(round).is_some_and(|speech| !speech.ended) {
            self.write(round, Splitter::finish);
        }
    }

    fn end(&mut self, round: u64, how: Step) {
        self.write(round, Splitter::finish);
        if let Some(speech) = self.speech_mut(round).filter(|speech| !speech.ended) {
            speech.ended = true;
            speech.items.push_back(Item::End(how));
        }
    }

    /// 切出来的句子：去括号里的旁白（施工 LV-21），过「念得出来」，没有可念的不合成；这一轮不合成了的记下没念；其余的排上、
    /// 交给合成。
    fn sentences(&mut self, round: u64, sentences: Vec<String>) {
        // 切句时认出来、没交出来的来源行（施工 LV-72）。
        let skipped = self
            .speech_mut(round)
            .map(|speech| speech.splitter.skipped())
            .unwrap_or_default();
        for chars in skipped {
            self.log.record(&Entry::Unspeakable { round, chars });
        }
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
            self.sentence(round, text, said, None);
        }
    }

    /// 要念的一句排上流水线；声音已经有了的（`clip`）不合成。
    fn sentence(&mut self, round: u64, text: String, said: String, clip: Option<Clip>) {
        self.next_sentence += 1;
        let id = self.next_sentence;
        // 念之前的禁词（施工 LV-14）：原文和念的字，任何一个带了就不念。
        let banned = self.banned.hit(&text).or_else(|| self.banned.hit(&said));
        let Some(speech) = self.speeches.iter_mut().find(|one| one.round == round) else {
            return;
        };
        speech.wrote = true;
        let muted = speech.failures >= self.config.failures_max && clip.is_none();
        if let Some(word) = banned {
            self.log.record(&Entry::Withheld { round, id, word });
        }
        if muted || banned.is_some() {
            return self.unsaid.push(Unsaid::lost(round, id, &text));
        }
        if clip.is_none() {
            let text = said.clone();
            self.jobs.push(Job::Synthesize { round, id, text });
        }
        speech.items.push_back(Item::Sentence(Pending {
            id,
            text,
            said,
            clip,
        }));
        // 满了：丢最旧的一句。
        let is_sentence = |item: &Item| matches!(item, Item::Sentence(_));
        if speech.items.len() > SPEECH_MAX
            && let Some(at) = speech.items.iter().position(is_sentence)
            && let Some(Item::Sentence(old)) = speech.items.remove(at)
        {
            self.unsaid.push(Unsaid::lost(round, old.id, &old.text));
            self.lost(Lost::Sentence, 1);
        }
    }

    /// 声音已经有了的一句（施工 LV-12）：先把切句攒着的半句交出去，再排在流水线最后，不交给合成；不属于正在说、还没说完的
    /// 那一轮的不播，记一笔，文字不空的告诉头脑没念。
    pub(super) fn voiced(&mut self, round: u64, text: String, clip: Clip) {
        if self.speech_mut(round).is_some_and(|speech| !speech.ended) {
            self.write(round, Splitter::finish);
            return self.sentence(round, text.clone(), text, Some(clip));
        }
        self.stale(Stale::Voice);
        if !text.trim().is_empty() {
            self.next_sentence += 1;
            let id = self.next_sentence;
            self.unsaid.push(Unsaid::new(round, id, &text));
        }
    }

    /// 合成好了一句（或者失败了）。不在流水线上的（作废了、被丢了）记一笔丢掉。
    pub(super) fn synthesized(&mut self, round: u64, id: u64, result: Result<Clip, String>) {
        let waits =
            |item: &Item| matches!(item, Item::Sentence(one) if one.id == id && one.clip.is_none());
        let found = self.speeches.iter_mut().find_map(|speech| {
            let at = speech.items.iter().position(waits)?;
            Some((speech, at))
        });
        let Some((speech, at)) = found else {
            return self.stale(Stale::Synthesized);
        };
        match result {
            Ok(made) => {
                speech.failures = 0;
                if let Some(Item::Sentence(pending)) = speech.items.get_mut(at) {
                    pending.clip = Some(made);
                }
            }
            Err(error) => {
                speech.failures += 1;
                speech.made.get_or_insert(false);
                let failed = speech.items.remove(at);
                let mute = speech.failures == self.config.failures_max;
                self.log.record(&Entry::SynthFailed { round, id, error });
                if let Some(Item::Sentence(failed)) = failed {
                    self.unsaid.push(Unsaid::lost(round, id, &failed.text));
                }
                if mute {
                    self.log.record(&Entry::Muted { round });
                    let before = self.unsaid.len();
                    self.drop_sentences(|one| one.round == round, |one| one.clip.is_none());
                    for one in &mut self.unsaid[before..] {
                        one.lost = true;
                    }
                }
            }
        }
    }

    /// 写好、还没合成好的都不念了：听到人说话以前写的。外面开的、还没有报它开始的一轮留着。
    pub(super) fn scrap(&mut self) {
        let before = self.unsaid.len();
        self.drop_sentences(|speech| !speech.is_blocked(), |_| true);
        if let Some(one) = self.unsaid.get(before) {
            let (round, step) = (one.round, Step::Scrapped);
            self.later.push_back(Event::Round { round, step });
        }
    }

    /// 让它停、换会话以前：后面等着的外面开的一轮马上报开始，它要回的才跟着手上的一起有结局。
    pub(super) fn unblock(&mut self) {
        let is_event = |item: &mut Item| matches!(item, Item::Event(_));
        for speech in &mut self.speeches {
            while let Some(Item::Event(event)) = speech.items.pop_front_if(is_event) {
                self.later.push_back(event);
            }
        }
    }

    /// 这一轮作废了、放下了：流水线不要了。
    pub(super) fn abandon(&mut self, round: u64) {
        self.drop_sentences(|speech| speech.round == round, |_| true);
        self.speeches.retain(|speech| speech.round != round);
    }

    /// `of` 挑出来的流水线上，`which` 挑出来的句子不念了。
    fn drop_sentences(&mut self, of: impl Fn(&Speech) -> bool, which: impl Fn(&Pending) -> bool) {
        for speech in self.speeches.iter_mut().filter(|speech| of(speech)) {
            let round = speech.round;
            let mut waiting = false;
            let mine = |item: &Item| matches!(item, Item::Sentence(one) if which(one));
            let items = std::mem::take(&mut speech.items).into_iter();
            let (gone, kept): (VecDeque<Item>, _) = items.partition(mine);
            speech.items = kept;
            for item in gone {
                if let Item::Sentence(one) = item {
                    waiting |= one.clip.is_none();
                    self.unsaid.push(Unsaid::new(round, one.id, &one.text));
                }
            }
            if waiting {
                self.jobs.push(Job::Forget { round });
            }
        }
    }

    /// 流水线最前面的一件，能报的报上去。外面开的一轮等前一条空了才轮到。
    pub(super) fn release(&mut self) -> bool {
        let Some(speech) = self.speeches.iter_mut().find(|one| !one.items.is_empty()) else {
            return false;
        };
        let round = speech.round;
        let ready = |item: &mut Item| !matches!(item, Item::Sentence(one) if one.clip.is_none());
        match speech.items.pop_front_if(ready) {
            None => return false,
            Some(Item::Event(event)) => self.later.push_back(event),
            Some(Item::Sentence(pending)) => {
                speech.made = Some(true);
                self.give(round, pending);
            }
            Some(Item::End(how)) => {
                // 要念的一句都没有合成出来：照出错报。
                let mute = speech.made == Some(false);
                let step = if mute { Step::Failed } else { how };
                if step == Step::Failed {
                    self.mark(round, RoundState::Interrupted);
                } else if !speech.wrote {
                    self.mark(round, RoundState::Silent);
                }
                self.speeches.retain(|speech| speech.round != round);
                self.later.push_back(Event::Round { round, step });
            }
        }
        true
    }

    /// 合成好的一句：记下它的声音，报「写好了一句」。
    fn give(&mut self, round: u64, pending: Pending) {
        let Pending {
            id,
            text,
            said,
            clip,
        } = pending;
        if self.given.len() >= GIVEN_MAX {
            let over = self.given.iter().position(|one| one.clip.is_none());
            let Some(at) = over else {
                self.unsaid.push(Unsaid::lost(round, id, &text));
                return self.lost(Lost::Sentence, 1);
            };
            self.given.remove(at);
        }
        self.given.push_back(Given::new(round, id, text, clip));
        let step = Step::Wrote {
            line: id,
            text: sound::sounds(&said),
        };
        self.later.push_back(Event::Round { round, step });
    }
}
