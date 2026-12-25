//! 测试用的舞台：认字、合成、嘴、头脑、记录全是假的，时间由测试给，每次调用、每件活（心脏交回的 [`Job`]）连同当时的时间记进
//! 同一本账。
//!
//! 平常几样东西自己演：人声照听的那一头真的先后来（开口 0.3 秒报、停 0.1 秒报、静 0.6 秒片段和结束一起到），认字 0.3 秒，合成一次
//! 一句，嘴收到就播、播满时长。头脑照 [`Stage::replies`] 里排好的回；没有排的由测试自己报。要自己交结果的，关掉那一样。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use voice_hear::{Confidence, Who};
use voice_turn::Outcome;

use crate::{
    Clip, Control, EngineConfig, Entry, Heart, Job, Msg, Piece, RoundState, Speakable, Spoken,
    Thought, Transcript, Written,
};

type Shared<T> = Arc<Mutex<T>>;

/// [`Stage::say`] 从开口到认出来。
pub(crate) const KNOWN: u64 = 1_900;

mod fakes;

use fakes::{Book, FakeBrain, FakeLog, FakeMouth};
pub(crate) use fakes::{Call, Plays, named_config, plain};

pub(crate) struct Stage {
    pub(crate) heart: Heart,
    pub(crate) book: Book,
    entries: Shared<Vec<Entry>>,
    pub(crate) now: u64,
    /// 排好的消息，照时间先后。
    scheduled: VecDeque<(u64, Msg)>,
    /// 之后要认的几段各是什么字；没有排的认出来是空的。
    texts: VecDeque<String>,
    /// 认字、合成、嘴自己演。
    pub(crate) auto_ear: bool,
    pub(crate) auto_synth: bool,
    pub(crate) auto_mouth: bool,
    /// 交给认字的几段。
    pub(crate) recognizing: Vec<u64>,
    /// 交给合成、还没交回的：轮、编号、文字，照先后。
    pub(crate) synthesizing: VecDeque<(u64, u64, String)>,
    /// 认一段要多久。
    pub(crate) ear_ms: u64,
    /// 之后交给嘴的怎么播。
    pub(crate) mouth: Plays,
    /// 合成一句要多久、合出来多长。
    pub(crate) synth_ms: u64,
    pub(crate) clip_ms: u64,
    /// 头脑依次怎么回：开轮以后过多久、写什么；空的是选择不说。
    pub(crate) replies: VecDeque<(u64, String)>,
    /// 嘴在播第几次。
    playing: Option<u64>,
    /// 嘴被叫停过几次。
    stops: u64,
}

impl Stage {
    pub(crate) fn new() -> Stage {
        Stage::with(named_config(), plain())
    }

    pub(crate) fn with(config: EngineConfig, speakable: Speakable) -> Stage {
        let book = Book::default();
        *book.owners.lock().unwrap() = Some(vec!["阿青".to_string()]);
        let entries: Shared<Vec<Entry>> = Arc::default();
        let heart = Heart::new(
            config,
            Box::new(FakeBrain(book.clone())),
            Arc::new(FakeMouth(book.clone())),
            Box::new(FakeLog(Arc::clone(&entries))),
            speakable,
        );
        Stage {
            heart,
            book,
            entries,
            now: 0,
            scheduled: VecDeque::new(),
            texts: VecDeque::new(),
            auto_ear: true,
            auto_synth: true,
            auto_mouth: true,
            recognizing: Vec::new(),
            synthesizing: VecDeque::new(),
            ear_ms: 300,
            mouth: Plays::Through,
            synth_ms: 100,
            clip_ms: 1_000,
            replies: VecDeque::new(),
            playing: None,
            stops: 0,
        }
    }

    pub(crate) fn owners(&self, owners: Option<&[&str]>) {
        let owners = owners.map(|names| names.iter().map(ToString::to_string).collect());
        *self.book.owners.lock().unwrap() = owners;
    }

    /// 头脑收不收开轮、并进。
    pub(crate) fn refuse(&self, refuses: bool) {
        *self.book.refuses.lock().unwrap() = refuses;
    }

    /// 之后每开一轮，过 1 秒整段写出一条，再结束。
    pub(crate) fn replies(&mut self, texts: &[&str]) {
        self.replies
            .extend(texts.iter().map(|text| (1_000, (*text).to_string())));
    }

    // ---- 时间 ----

    pub(crate) fn schedule(&mut self, at: u64, msg: Msg) {
        let index = self.scheduled.partition_point(|(when, _)| *when <= at);
        self.scheduled.insert(index, (at, msg));
    }

    /// 走到 `until`：到点的「到点了」和排好的消息照先后交。
    pub(crate) fn advance(&mut self, until: u64) {
        while self.walk(until) {}
        self.now = self.now.max(until);
    }

    /// 下一步什么时候、交什么；到点的没有消息。
    pub(crate) fn peek(&self, until: u64) -> Option<(u64, Option<Msg>)> {
        let due = self.heart.deadline().map(|at| (at, None));
        let next = self.scheduled.front();
        let next = next.map(|(at, msg)| (*at, Some(msg.clone())));
        let first = match (due, next) {
            (Some(due), Some(next)) if next.0 <= due.0 => Some(next),
            (due, next) => due.or(next),
        };
        first.filter(|(at, _)| *at <= until)
    }

    /// 走一步；`until` 以前没有事了是假。
    pub(crate) fn walk(&mut self, until: u64) -> bool {
        let due = self.heart.deadline().filter(|at| *at <= until);
        let next = self.scheduled.front().map(|(at, _)| *at);
        match (due, next.filter(|at| *at <= until)) {
            (Some(due), next) if next.is_none_or(|next| next > due) => {
                self.deliver(due, Msg::Tick);
            }
            (_, Some(_)) => {
                if let Some((at, msg)) = self.scheduled.pop_front() {
                    self.deliver(at, msg);
                }
            }
            _ => return false,
        }
        true
    }

    /// 走到 `at`，再交 `msg`。
    pub(crate) fn at(&mut self, at: u64, msg: Msg) {
        self.advance(at);
        self.deliver(at, msg);
    }

    fn deliver(&mut self, at: u64, msg: Msg) {
        self.now = self.now.max(at);
        *self.book.clock.lock().unwrap() = self.now;
        if matches!(
            msg,
            Msg::Mouth(Spoken::Ended { .. } | Spoken::Failed { .. })
        ) {
            *self.book.sounding.lock().unwrap() = None;
        }
        let made = matches!(msg, Msg::Synthesized { .. }) && self.auto_synth;
        if made {
            self.synthesizing.pop_front();
        }
        let seen = self.book.calls.lock().unwrap().len();
        let jobs = self.heart.step(self.now, msg);
        let fresh = self.book.calls.lock().unwrap()[seen..].to_vec();
        for (_, call) in fresh {
            self.react(&call);
        }
        if made {
            self.make_next();
        }
        for job in jobs {
            self.job(job);
        }
    }

    /// 嘴、头脑听到叫它们的，自己演。
    fn react(&mut self, call: &Call) {
        match call {
            Call::Stop => {
                self.stops += 1;
                *self.book.sounding.lock().unwrap() = None;
                if let Some(id) = self.playing.take().filter(|_| self.auto_mouth) {
                    let its = |msg: &Msg| matches!(msg, Msg::Mouth(Spoken::Started { id: of } | Spoken::Ended { id: of } | Spoken::Failed { id: of, .. }) if *of == id);
                    self.scheduled.retain(|(_, msg)| !its(msg));
                    self.schedule(self.now, Msg::Mouth(Spoken::Stopped { id }));
                }
            }
            &Call::Open { round, .. } => {
                if let Some((after, text)) = self.replies.pop_front() {
                    let at = self.now + after;
                    self.schedule(at, Msg::Brain(Thought::Text { round, text }));
                    self.schedule(at + 50, Msg::Brain(Thought::Ended { round }));
                }
            }
            Call::Interrupt(round) => self.scheduled.retain(|(_, msg)| match msg {
                Msg::Brain(Thought::Text { round: of, .. } | Thought::Ended { round: of }) => {
                    of != round
                }
                _ => true,
            }),
            _ => {}
        }
    }

    fn job(&mut self, job: Job) {
        match job {
            Job::Recognize { piece, .. } => {
                self.book.add(Call::Recognize(piece));
                self.recognizing.push(piece);
                if self.auto_ear {
                    let text = self.texts.pop_front().unwrap_or_default();
                    let result = Ok(Transcript { text, clear: true });
                    self.schedule(self.now + self.ear_ms, Msg::Transcribed { piece, result });
                }
            }
            Job::Synthesize { round, id, text } => {
                self.book.add(Call::Synthesize(text.clone()));
                self.synthesizing.push_back((round, id, text));
                if self.auto_synth && self.synthesizing.len() == 1 {
                    self.make_next();
                }
            }
            Job::Forget { round } => {
                self.book.add(Call::Forget(round));
                // 正在合成的那一句照样会交回来。
                let mut index = 0;
                let making = usize::from(self.auto_synth);
                self.synthesizing.retain(|(of, _, _)| {
                    index += 1;
                    *of != round || index <= making
                });
            }
            // 停下以前排的，嘴不播（运行时那一头的 `gate.rs`）。
            Job::Play { id, stops, .. } if stops != self.stops => {
                self.schedule(self.now, Msg::Mouth(Spoken::Stopped { id }));
            }
            Job::Play { id, clip, .. } => {
                let text = String::from_utf8_lossy(&clip.audio).into_owned();
                self.book.add(Call::Play(text));
                self.playing = Some(id);
                if self.auto_mouth {
                    *self.book.sounding.lock().unwrap() = Some((self.now, clip.duration));
                    self.schedule(self.now, Msg::Mouth(Spoken::Started { id }));
                    let end = self.now + clip.duration;
                    let error = "坏了".to_string();
                    match self.mouth {
                        Plays::Through => self.schedule(end, Msg::Mouth(Spoken::Ended { id })),
                        Plays::Breaks => {
                            let half = self.now + clip.duration / 2;
                            self.schedule(half, Msg::Mouth(Spoken::Failed { id, error }));
                        }
                        Plays::Forgets => {}
                    }
                }
            }
        }
    }

    /// 合成的那一头开始做最早的一句；`✗` 开头的合成不了。
    fn make_next(&mut self) {
        if let Some((round, id, text)) = self.synthesizing.front().cloned() {
            let result = self.made(&text);
            let msg = Msg::Synthesized { round, id, result };
            self.schedule(self.now + self.synth_ms, msg);
        }
    }

    fn made(&self, text: &str) -> Result<Clip, String> {
        let clip = Clip {
            audio: text.as_bytes().to_vec(),
            duration: self.clip_ms,
        };
        (!text.starts_with('✗'))
            .then_some(clip)
            .ok_or("坏了".to_string())
    }

    /// 自己交最早那一句的合成结果（关掉了 [`Stage::auto_synth`] 的）。
    pub(crate) fn synth(&mut self, at: u64, result: Result<u64, &str>) {
        let (round, id, text) = self.synthesizing.pop_front().expect("有在合成的");
        let audio = text.into_bytes();
        let result = result
            .map(|duration| Clip { audio, duration })
            .map_err(ToString::to_string);
        self.at(at, Msg::Synthesized { round, id, result });
    }

    // ---- 人 ----

    /// 阿青（登记的，把握确定）从 `at` 说到 `at + 1000`；走到认出来的那一刻，交回这一行的编号。
    pub(crate) fn say(&mut self, at: u64, text: &str) -> u64 {
        self.voice(at, 1_000, &[("阿青", text)]);
        self.advance(at + KNOWN);
        *self.book.ids.lock().unwrap()
    }

    /// 从 `at` 起 `ms` 毫秒的一段人声，切成几个人的几段，各是什么字；空的是没有字。只排好，不走。
    pub(crate) fn voice(&mut self, at: u64, ms: u64, pieces: &[(&str, &str)]) {
        let end = at + ms;
        if ms >= 300 {
            self.schedule(at + 300, Msg::Onset { at });
            self.schedule(end + 100, Msg::Pause { at: end });
        }
        let many = u64::try_from(pieces.len()).unwrap();
        for ((speaker, text), index) in pieces.iter().zip(0..) {
            self.texts.push_back((*text).to_string());
            let piece = Piece {
                start: at + ms * index / many,
                end: at + ms * (index + 1) / many,
                audio: vec![0.1; 16],
                speaker: Some(Who::Named((*speaker).to_string())),
                confidence: Confidence::Sure,
            };
            self.schedule(end + 600, Msg::Piece(piece));
        }
        self.schedule(end + 600, Msg::Quiet { at: end });
    }

    /// 来一条弹幕，交回它的编号。
    pub(crate) fn chat(&mut self, at: u64) -> u64 {
        self.chat_saying(at, "")
    }

    pub(crate) fn chat_saying(&mut self, at: u64, text: &str) -> u64 {
        let id = self.book.id();
        let text = text.to_string();
        self.at(at, Msg::Written(Written::Chat { id, text }));
        id
    }

    /// 来一份礼物。
    pub(crate) fn paid(&mut self, at: u64, names: &[&str]) -> u64 {
        let id = self.book.id();
        let names = names.iter().map(ToString::to_string).collect();
        self.at(at, Msg::Written(Written::Paid { id, names }));
        id
    }

    pub(crate) fn press(&mut self, at: u64, control: Control) {
        self.at(at, Msg::Control(control));
    }

    // ---- 头脑 ----

    pub(crate) fn think(&mut self, at: u64, thought: Thought) {
        self.at(at, Msg::Brain(thought));
    }

    pub(crate) fn text(&mut self, at: u64, round: u64, text: &str) {
        let text = text.to_string();
        self.think(at, Thought::Text { round, text });
    }

    pub(crate) fn end(&mut self, at: u64, round: u64) {
        self.think(at, Thought::Ended { round });
    }

    /// 外面开的一轮，交回开它的那一条。
    pub(crate) fn foreign(&mut self, at: u64, round: u64, owner: bool) -> u64 {
        let id = self.book.id();
        self.think(at, Thought::Foreign { round, id, owner });
        id
    }

    // ---- 看账 ----

    /// 正在播的那一段什么时候播完。
    pub(crate) fn sounds_until(&self) -> Option<u64> {
        let sounding = *self.book.sounding.lock().unwrap();
        sounding.map(|(since, ms)| since + ms)
    }

    /// 账上所有的笔（带时间）。
    pub(crate) fn timed(&self) -> Vec<(u64, Call)> {
        self.book.calls.lock().unwrap().clone()
    }

    /// 第 `seen` 笔以后的。
    pub(crate) fn since(&self, seen: usize) -> Vec<(u64, Call)> {
        self.book.calls.lock().unwrap()[seen..].to_vec()
    }

    pub(crate) fn calls(&self) -> Vec<Call> {
        self.timed().into_iter().map(|(_, call)| call).collect()
    }

    /// 账上挑出来的几笔。
    pub(crate) fn pick<T>(&self, pick: impl Fn(Call) -> Option<T>) -> Vec<T> {
        self.calls().into_iter().filter_map(pick).collect()
    }

    /// 最近开的是哪一轮。
    pub(crate) fn round(&self) -> u64 {
        self.opened().last().expect("开过轮").0
    }

    /// 开过的轮，和交给它的几条。
    pub(crate) fn opened(&self) -> Vec<(u64, Vec<u64>)> {
        self.pick(|call| match call {
            Call::Open { round, items, .. } => Some((round, items)),
            _ => None,
        })
    }

    /// 念过的，一遍一条。
    pub(crate) fn plays(&self) -> Vec<String> {
        self.pick(|call| match call {
            Call::Play(text) => Some(text),
            _ => None,
        })
    }

    /// 每一轮要补的名字。
    pub(crate) fn names(&self) -> Vec<Vec<String>> {
        self.pick(|call| match call {
            Call::Open { names, .. } => Some(names),
            _ => None,
        })
    }

    /// 上过字幕的，一遍一条。
    pub(crate) fn shown(&self) -> Vec<String> {
        let shown = self.entries().into_iter().filter_map(|entry| match entry {
            Entry::Saying { text, .. } => Some(text),
            _ => None,
        });
        shown.collect()
    }

    pub(crate) fn synthesized(&self) -> Vec<String> {
        self.pick(|call| match call {
            Call::Synthesize(text) => Some(text),
            _ => None,
        })
    }

    /// 没念的，照告诉头脑的先后；头一个是有人说话才没念的，后一个是念不出来的。
    pub(crate) fn unsaid(&self) -> Vec<String> {
        self.pick(|call| Some(call.unread()?.0)).concat()
    }

    pub(crate) fn unspeakable(&self) -> Vec<String> {
        self.pick(|call| Some(call.unread()?.1)).concat()
    }

    /// 念到了哪里，照告诉头脑的先后：念完的几句、停在哪里。
    pub(crate) fn heard(&self) -> Vec<(Vec<String>, String)> {
        self.pick(|call| match call {
            Call::Cut { heard, .. } => {
                heard.map(|heard| (heard.done, heard.cut.unwrap_or_default()))
            }
            _ => None,
        })
    }

    /// 每一条的结局，照先后。
    pub(crate) fn settled(&self) -> Vec<(u64, Outcome)> {
        self.pick(|call| match call {
            Call::Settle(id, outcome) => Some((id, outcome)),
            _ => None,
        })
    }

    pub(crate) fn entries(&self) -> Vec<Entry> {
        self.entries.lock().unwrap().clone()
    }

    /// 记录里有多少条满足 `test`。
    pub(crate) fn logged(&self, test: impl Fn(&Entry) -> bool) -> usize {
        self.entries().iter().filter(|entry| test(entry)).count()
    }

    /// 这一轮记过的几笔。
    pub(crate) fn states(&self, round: u64) -> Vec<RoundState> {
        let entries = self.entries().into_iter();
        let its = entries.filter_map(|entry| match entry {
            Entry::Round { round: of, state } if of == round => Some(state),
            _ => None,
        });
        its.collect()
    }
}
