//! 测试用的舞台：五样东西全是假的，时间由测试给，每次调用、每件活（心脏交回的 [`Job`]）连同当时的时间记进同一本账，活的结果由测
//! 试交回。嘴可以自动扮演：收到播的活立刻报开始，过了这一段的时长报播完；被叫停时撤掉播完，报被停了。

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use voice_floor::{Mode, Reason, Start};
use voice_hear::{Confidence, Who};

use crate::{
    Brain, Clip, EngineConfig, Entry, Heard, Heart, Job, Line, Log, Mouth, Msg, Piece, Played,
    Speakable, Spoken, Thought, Transcript,
};

pub(crate) type Shared<T> = Arc<Mutex<T>>;

/// 账上的一笔。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Call {
    Recognize(u64),
    Record(Line),
    Start {
        round: u64,
        reason: Reason,
        lines: Vec<String>,
        mode: Mode,
    },
    Merge {
        round: u64,
        lines: Vec<String>,
        quiet: bool,
    },
    Interrupt {
        round: u64,
        heard: Heard,
    },
    Cancel(u64),
    /// 头脑听说有人口头让它停（施工 LV-47）。
    Hushed,
    Unsaid {
        round: u64,
        texts: Vec<String>,
    },
    /// 请头脑写、收回、不回了（施工 LV-70）。
    Invite(Vec<String>),
    Recall(String),
    Late(Vec<String>),
    Synthesize {
        round: u64,
        id: u64,
        text: String,
    },
    Forget(u64),
    Play(u64),
    Volume(f32),
    Position,
    Stop,
    EndUtterance,
}

/// 账本和钟（假的头脑、嘴记账时要知道现在几点）。
#[derive(Clone, Default)]
pub(crate) struct Book {
    pub(crate) calls: Shared<Vec<(u64, Call)>>,
    pub(crate) clock: Shared<u64>,
}

impl Book {
    pub(crate) fn add(&self, call: Call) {
        let now = *self.clock.lock().unwrap();
        self.calls.lock().unwrap().push((now, call));
    }
}

pub(crate) struct FakeBrain {
    pub(crate) book: Book,
    pub(crate) lines: u64,
    /// 主人的名字（施工 LV-47 乙）。
    pub(crate) owners: Shared<Vec<String>>,
}

impl Brain for FakeBrain {
    fn record(&mut self, line: &Line) -> String {
        self.book.add(Call::Record(line.clone()));
        self.lines += 1;
        format!("L{}", self.lines)
    }

    fn start(&mut self, start: &Start) {
        self.book.add(Call::Start {
            round: start.round,
            reason: start.reason,
            lines: start.lines.clone(),
            mode: start.situation.mode,
        });
    }

    fn merge(&mut self, round: u64, lines: &[String], quiet: bool) {
        self.book.add(Call::Merge {
            round,
            lines: lines.to_vec(),
            quiet,
        });
    }

    fn interrupt(&mut self, round: u64, heard: &Heard) {
        self.book.add(Call::Interrupt {
            round,
            heard: heard.clone(),
        });
    }

    fn cancel(&mut self, round: u64) {
        self.book.add(Call::Cancel(round));
    }

    fn unsaid(&mut self, round: u64, texts: &[String]) {
        self.book.add(Call::Unsaid {
            round,
            texts: texts.to_vec(),
        });
    }

    fn invite(&mut self, ids: &[String]) {
        self.book.add(Call::Invite(ids.to_vec()));
    }

    fn recall(&mut self, id: &str) {
        self.book.add(Call::Recall(id.to_string()));
    }

    fn late(&mut self, ids: &[String]) {
        self.book.add(Call::Late(ids.to_vec()));
    }

    fn hushed(&mut self) {
        self.book.add(Call::Hushed);
    }

    fn owners(&self) -> Vec<String> {
        self.owners.lock().unwrap().clone()
    }
}

pub(crate) struct FakeMouth {
    pub(crate) book: Book,
    pub(crate) position: Shared<Option<u64>>,
}

impl Mouth for FakeMouth {
    fn play(&self, _clip: &Clip) -> Played {
        Played::Finished
    }

    fn set_volume(&self, volume: f32) {
        self.book.add(Call::Volume(volume));
    }

    fn stop(&self) {
        self.book.add(Call::Stop);
    }

    fn position(&self) -> Option<u64> {
        self.book.add(Call::Position);
        *self.position.lock().unwrap()
    }
}

pub(crate) struct FakeLog(pub(crate) Shared<Vec<Entry>>);

impl Log for FakeLog {
    fn record(&mut self, entry: &Entry) {
        self.0.lock().unwrap().push(entry.clone());
    }
}

pub(crate) struct Stage {
    pub(crate) heart: Heart,
    pub(crate) book: Book,
    pub(crate) entries: Shared<Vec<Entry>>,
    pub(crate) position: Shared<Option<u64>>,
    /// 头脑给的主人名单（施工 LV-47 乙）。
    pub(crate) owners: Shared<Vec<String>>,
    pub(crate) now: u64,
    /// 交给认字、还没交回的片段。
    pub(crate) recognizing: Vec<u64>,
    /// 交给合成、还没交回的句子（轮、编号、文字），照先后。
    pub(crate) synthesizing: VecDeque<(u64, u64, String)>,
    auto_mouth: bool,
    /// 自动扮演的嘴排好的事件：时间、消息。
    scheduled: Vec<(u64, Msg)>,
    /// 账上看到第几笔了（找新的「停下」、新的「请头脑写」）。
    stops_seen: usize,
    /// 引擎一请就报好的（[`Stage::post`] 交来的，施工 LV-70）。
    prompt: Vec<String>,
    playing: Option<u64>,
    /// 最近一次播的活带着的「停下」次数。
    pub(crate) last_stops: Option<u64>,
    /// 交给嘴的每一段声音：句子的编号和那一段声音（施工 LV-62：看重播的是不是整段）。
    pub(crate) clips: Vec<(u64, Clip)>,
}

/// 默认的「念得出来」：原样念。
pub(crate) fn plain() -> Speakable {
    Box::new(|text: &str| Some(text.to_string()))
}

/// 配置里 AI 的名字是「小满」。普通的文字不用先让主播一步（施工 LV-70 的 `give_way`，默认 4 秒；这里是 0）：别的规则照原来的
/// 时刻看，让多久在场控里测。
pub(crate) fn named_config() -> EngineConfig {
    let mut config = EngineConfig {
        names: vec!["小满".to_string()],
        ..EngineConfig::default()
    };
    config.floor.give_way = 0;
    config
}

impl Stage {
    pub(crate) fn new(config: EngineConfig) -> Stage {
        Stage::with(config, plain())
    }

    pub(crate) fn with(config: EngineConfig, speakable: Speakable) -> Stage {
        let book = Book::default();
        let entries: Shared<Vec<Entry>> = Arc::default();
        let position: Shared<Option<u64>> = Arc::default();
        let owners: Shared<Vec<String>> = Arc::default();
        let heart = Heart::new(
            config,
            Box::new(FakeBrain {
                book: book.clone(),
                lines: 0,
                owners: Arc::clone(&owners),
            }),
            Arc::new(FakeMouth {
                book: book.clone(),
                position: Arc::clone(&position),
            }),
            Box::new(FakeLog(Arc::clone(&entries))),
            speakable,
        );
        Stage {
            heart,
            book,
            entries,
            position,
            owners,
            now: 0,
            recognizing: Vec::new(),
            synthesizing: VecDeque::new(),
            auto_mouth: true,
            scheduled: Vec::new(),
            stops_seen: 0,
            prompt: Vec::new(),
            playing: None,
            last_stops: None,
            clips: Vec::new(),
        }
    }

    /// 嘴不自动扮演：开始、播完由测试交。
    #[must_use]
    pub(crate) fn manual_mouth(mut self) -> Stage {
        self.auto_mouth = false;
        self
    }

    /// 走到 `at`（到点的「到点了」和自动扮演的嘴的事件照时间先后交），再交 `msg`。
    pub(crate) fn at(&mut self, at: u64, msg: Msg) {
        self.advance(at);
        self.deliver(at, msg);
    }

    /// 走到 `at`，交一条文字（`Msg::Written`），引擎一请头脑写就报好（`Msg::Ready`）：宿主那一头当场写出了第一句（施工 LV-43
    /// 起引擎不再替宿主报好；施工 LV-70 起请了才写，原来是一交来就报好）。
    pub(crate) fn post(&mut self, at: u64, msg: Msg) {
        if let Msg::Written(written) = &msg {
            self.prompt.push(written.id.clone());
        }
        self.at(at, msg);
        self.advance(at);
    }

    /// 走到 `until`。
    pub(crate) fn advance(&mut self, until: u64) {
        for _ in 0..100_000 {
            let due = self.heart.deadline().filter(|at| *at <= until);
            let next = self
                .scheduled
                .first()
                .map(|(at, _)| *at)
                .filter(|at| *at <= until);
            match (due, next) {
                (Some(due), Some(next)) if next > due => self.deliver(due, Msg::Tick),
                (Some(due), None) => self.deliver(due, Msg::Tick),
                (_, Some(_)) => self.scheduled_one(),
                (None, None) => break,
            }
        }
        self.now = self.now.max(until);
    }

    fn scheduled_one(&mut self) {
        let (at, msg) = self.scheduled.remove(0);
        self.deliver(at, msg);
    }

    fn deliver(&mut self, at: u64, msg: Msg) {
        self.now = self.now.max(at);
        *self.book.clock.lock().unwrap() = self.now;
        let jobs = self.heart.step(self.now, msg);
        self.watch_stops();
        for job in jobs {
            self.job(job);
        }
    }

    fn schedule(&mut self, at: u64, msg: Msg) {
        let index = self.scheduled.partition_point(|(when, _)| *when <= at);
        self.scheduled.insert(index, (at, msg));
    }

    /// 自动扮演的嘴被叫停了：撤掉排好的播完，报被停了。请头脑写的是 [`Stage::post`] 交来的：当场报好。
    fn watch_stops(&mut self) {
        let (stopped, invited, seen) = {
            let calls = self.book.calls.lock().unwrap();
            let fresh = calls.get(self.stops_seen..).unwrap_or_default();
            let invited: Vec<Vec<String>> = fresh
                .iter()
                .filter_map(|(_, call)| match call {
                    Call::Invite(ids) => Some(ids.clone()),
                    _ => None,
                })
                .collect();
            (
                fresh.iter().any(|(_, call)| *call == Call::Stop),
                invited,
                calls.len(),
            )
        };
        self.stops_seen = seen;
        for ids in invited {
            if ids.iter().all(|id| self.prompt.contains(id)) {
                self.schedule(self.now, Msg::Ready { id: ids[0].clone() });
            }
        }
        if stopped
            && self.auto_mouth
            && let Some(id) = self.playing.take()
        {
            self.scheduled.retain(|(_, msg)| match msg {
                Msg::Mouth(Spoken::Ended { id: e } | Spoken::Started { id: e }) => *e != id,
                _ => true,
            });
            self.schedule(self.now, Msg::Mouth(Spoken::Stopped { id }));
        }
    }

    fn job(&mut self, job: Job) {
        match job {
            Job::Recognize { piece, .. } => {
                self.book.add(Call::Recognize(piece));
                self.recognizing.push(piece);
            }
            Job::Synthesize { round, id, text } => {
                self.book.add(Call::Synthesize {
                    round,
                    id,
                    text: text.clone(),
                });
                self.synthesizing.push_back((round, id, text));
            }
            Job::Forget { round } => {
                self.book.add(Call::Forget(round));
                self.synthesizing.retain(|(r, _, _)| *r != round);
            }
            Job::Play { id, clip, stops } => {
                self.book.add(Call::Play(id));
                self.last_stops = Some(stops);
                self.clips.push((id, clip.clone()));
                if self.auto_mouth {
                    self.playing = Some(id);
                    self.schedule(self.now, Msg::Mouth(Spoken::Started { id }));
                    self.schedule(self.now + clip.duration, Msg::Mouth(Spoken::Ended { id }));
                }
            }
            Job::EndUtterance => self.book.add(Call::EndUtterance),
        }
    }

    /// 交一个片段，交回心脏给它的编号。
    pub(crate) fn piece(
        &mut self,
        at: u64,
        span: (u64, u64),
        speaker: Option<Who>,
        confidence: Confidence,
    ) -> u64 {
        let piece = Piece {
            start: span.0,
            end: span.1,
            audio: vec![0.1; 16],
            speaker,
            confidence,
        };
        self.at(at, Msg::Piece(piece));
        *self.recognizing.last().unwrap()
    }

    /// 交回认出来的字。
    pub(crate) fn heard(&mut self, at: u64, piece: u64, text: &str, clear: bool) {
        let result = Ok(Transcript {
            text: text.to_string(),
            clear,
        });
        self.at(at, Msg::Transcribed { piece, result });
    }

    /// 头脑的事件。
    pub(crate) fn think(&mut self, at: u64, thought: Thought) {
        self.at(at, Msg::Brain(thought));
    }

    /// 交回最早那一句的合成结果：`Ok(时长)` 或者 `Err(说明)`。
    pub(crate) fn synth(&mut self, at: u64, result: Result<u64, &str>) {
        let (round, id, text) = self.synthesizing.pop_front().unwrap();
        let result = result
            .map(|duration| Clip {
                audio: text.into_bytes(),
                duration,
            })
            .map_err(ToString::to_string);
        self.at(at, Msg::Synthesized { round, id, result });
    }

    /// 合成的都交回，每句 `duration` 毫秒。
    pub(crate) fn synth_all(&mut self, at: u64, duration: u64) {
        while !self.synthesizing.is_empty() {
            self.synth(at, Ok(duration));
        }
    }

    /// 一个人（登记的「阿青」，把握确定）从 `at` 说到 `at + 1000`，100 毫秒后认出 `text`。交回片段的编号。
    pub(crate) fn say(&mut self, at: u64, text: &str) -> u64 {
        self.at(at, Msg::Onset { at });
        self.at(at + 1000, Msg::Quiet { at: at + 1000 });
        let piece = self.piece(
            at + 1000,
            (at, at + 1000),
            Some(Who::Named("阿青".to_string())),
            Confidence::Sure,
        );
        self.heard(at + 1100, piece, text, true);
        piece
    }

    /// 账上所有的笔（不带时间）。
    pub(crate) fn calls(&self) -> Vec<Call> {
        self.timed().into_iter().map(|(_, call)| call).collect()
    }

    /// 账上所有的笔（带时间）。
    pub(crate) fn timed(&self) -> Vec<(u64, Call)> {
        self.book.calls.lock().unwrap().clone()
    }

    /// 最近一次开始的是哪一轮。
    pub(crate) fn round(&self) -> u64 {
        self.calls()
            .iter()
            .rev()
            .find_map(|call| match call {
                Call::Start { round, .. } => Some(*round),
                _ => None,
            })
            .unwrap()
    }

    /// 播过的句子的编号和时间。
    pub(crate) fn plays(&self) -> Vec<(u64, u64)> {
        self.timed()
            .into_iter()
            .filter_map(|(at, call)| match call {
                Call::Play(id) => Some((at, id)),
                _ => None,
            })
            .collect()
    }

    /// 记录里有多少条满足 `test`。
    pub(crate) fn logged(&self, test: impl Fn(&Entry) -> bool) -> usize {
        self.entries
            .lock()
            .unwrap()
            .iter()
            .filter(|e| test(e))
            .count()
    }
}
