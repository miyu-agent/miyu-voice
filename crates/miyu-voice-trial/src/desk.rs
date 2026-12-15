//! 头脑的真实现（施工 LV-5 第二节乙）：引擎在心脏的线程上叫 [`TalkBrain`]，它马上回（行号自己发），把要调核心的事排进
//! 一条队列；[`Desk`] 在自己的一个线程上照先后做。所以开始一轮时它回的那几行一定已经记进会话、序号已经拿到。
//!
//! 会话：平台 `talk`，场所 `talk:local`，群，沙盒关掉，不显示图片（`venue.session`）。新造的会话记一次「回答是念出来的」
//! （[`crate::words::INTRO`]）。听到的每一句记成旁听（`session.send` 带 `as`、`venue.msg`、`ambient: true`），身份是
//! `talk:owner`（主人）或者 `talk:<花名册里的写法>`；说话人的写法（`venue.name`）照建会话时那一句说明：认人的把握是「可能」的，
//! 名字后面加 `?`（施工 LV-6），身份不加。开始一轮、并进调 `session.respond`；打断调 `session.interrupt`
//! （排着的留着）再记「听到了哪里」；没说出来的句子记一笔。会话被删了（`session_not_found`）重开一个、这一句重发一次，
//! 照语音助手（施工 VO-54）。

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use miyu_ext::{Core, CoreError};
use serde_json::{Value, json};
use voice_engine::{Brain, Heard, LINES_MAX, Line, Thought};
use voice_floor::Start;
use voice_hear::Confidence;

use crate::journal::Journal;
use crate::turns::Turns;
use crate::words;

/// 场所编号。
pub const VENUE: &str = "talk:local";
/// 主人在这个平台上的身份，同清单 `[connection] owner`。
pub const OWNER: &str = "talk:owner";
/// 场所插件的名字：`stay_silent` 只在这个场所里给。
pub const PLUGIN: &str = "voice-trial";
/// 排着要调核心的事最多几件；满了丢新来的、记一笔（引擎的心脏不能等）。
pub const QUEUE_MAX: usize = 256;

/// 要调核心的一件事。
#[derive(Debug, Clone, PartialEq)]
pub enum Work {
    /// 开会话（起来时、会话没了时）。
    Open,
    /// 记一行台本，`id` 是交给引擎的行号。
    Record {
        /// 行号。
        id: String,
        /// 这一行。
        line: Line,
    },
    /// 开始一轮。
    Start(Start),
    /// 并进几行。
    Merge {
        /// 哪一轮。
        round: u64,
        /// 行号。
        lines: Vec<String>,
    },
    /// 打断一轮。
    Interrupt {
        /// 哪一轮。
        round: u64,
        /// 听到了哪里。
        heard: Heard,
    },
    /// 没说出来的句子。
    Unsaid {
        /// 这几句。
        texts: Vec<String>,
    },
}

/// 头脑的事件交到哪里（引擎的 [`voice_engine::Handle::brain`]；测试里换成记下来）。
pub type Sink = Box<dyn Fn(Thought) + Send + Sync>;

/// 两边共用的：会话编号、会话的人格、主人是谁、跟着的轮、头脑的事件交到哪里。
#[derive(Default)]
pub struct Shared {
    /// 现在的会话。
    pub session: Mutex<Option<String>>,
    /// 会话的人格（订阅时核心交回的）：合成时带上。
    pub persona: Mutex<Option<String>>,
    /// 主人在花名册里的写法。
    pub owner: Mutex<Option<String>>,
    /// 跟着的轮。
    pub turns: Mutex<Turns>,
    /// 头脑的事件交到哪里（引擎起来以后才有）。
    pub sink: OnceLock<Sink>,
}

impl Shared {
    /// 交给引擎一个头脑的事件（引擎还没起来的丢掉）。
    pub fn think(&self, thought: Thought) {
        if let Some(sink) = self.sink.get() {
            sink(thought);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 交给引擎的头脑：马上回，事情排给 [`Desk`]。
pub struct TalkBrain {
    work: SyncSender<Work>,
    next: u64,
    journal: Arc<Journal>,
}

impl TalkBrain {
    /// 往 `work` 里排事。
    #[must_use]
    pub fn new(work: SyncSender<Work>, journal: Arc<Journal>) -> TalkBrain {
        TalkBrain {
            work,
            next: 0,
            journal,
        }
    }

    fn send(&self, work: Work) {
        if let Err(TrySendError::Full(work) | TrySendError::Disconnected(work)) =
            self.work.try_send(work)
        {
            self.journal
                .note("desk", json!({"dropped": format!("{work:?}")}));
        }
    }
}

impl Brain for TalkBrain {
    fn record(&mut self, line: &Line) -> String {
        self.next += 1;
        let id = format!("L{}", self.next);
        self.send(Work::Record {
            id: id.clone(),
            line: line.clone(),
        });
        id
    }

    fn start(&mut self, start: &Start) {
        self.send(Work::Start(start.clone()));
    }

    fn merge(&mut self, round: u64, lines: &[String]) {
        self.send(Work::Merge {
            round,
            lines: lines.to_vec(),
        });
    }

    fn interrupt(&mut self, round: u64, heard: &Heard) {
        self.send(Work::Interrupt {
            round,
            heard: heard.clone(),
        });
    }

    fn unsaid(&mut self, _round: u64, texts: &[String]) {
        self.send(Work::Unsaid {
            texts: texts.to_vec(),
        });
    }
}

/// 照先后调核心的那一个。
pub struct Desk {
    core: Core,
    shared: Arc<Shared>,
    journal: Arc<Journal>,
    /// 建会话时带的人格、预设（空的不带）。
    persona: String,
    preset: String,
    /// 行号 → 会话里的序号、说话人。
    lines: VecDeque<(String, u64, String)>,
    /// 平台消息编号的前缀（这个进程起来的时刻）和序号。
    stamp: u128,
    sent: u64,
}

/// 会话没了（删了的也这样回）。
fn gone(error: &CoreError) -> bool {
    error.reason.as_deref() == Some("session_not_found")
}

impl Desk {
    /// `persona`、`preset` 是建会话时用的（空的照核心的默认）。
    #[must_use]
    pub fn new(
        core: Core,
        shared: Arc<Shared>,
        journal: Arc<Journal>,
        persona: String,
        preset: String,
    ) -> Desk {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        Desk {
            core,
            shared,
            journal,
            persona,
            preset,
            lines: VecDeque::new(),
            stamp,
            sent: 0,
        }
    }

    /// 一件件做，直到排事的一头都丢掉了。
    pub fn run(mut self, work: &Receiver<Work>) {
        while let Ok(next) = work.recv() {
            self.handle(next);
        }
    }

    /// 做一件。
    pub fn handle(&mut self, work: Work) {
        match work {
            Work::Open => {
                if let Err(why) = self.open() {
                    self.journal.note("open", json!({"error": why}));
                }
            }
            Work::Record { id, line } => self.record(id, &line),
            Work::Start(start) => self.start(&start),
            Work::Merge { round, lines } => self.merge(round, &lines),
            Work::Interrupt { round, heard } => self.interrupt(round, &heard),
            Work::Unsaid { texts } => {
                self.note(&words::unsaid(&texts));
            }
        }
    }

    /// 现在的会话；还没开成的（起来时核心拒了）再开一次。
    fn session(&mut self) -> Option<String> {
        if lock(&self.shared.session).is_none() {
            let _ = self.open();
        }
        lock(&self.shared.session).clone()
    }

    /// 调一次核心，记下被拒的。
    fn call(&self, method: &str, params: Value) -> Result<Value, CoreError> {
        let answer = self.core.call(method, params);
        if let Err(error) = &answer {
            self.journal.note(
                "core",
                json!({"method": method, "reason": error.reason, "message": error.message}),
            );
        }
        answer
    }

    /// 打开（找回或者造）这个场所的会话，订阅它。
    ///
    /// # Errors
    ///
    /// 核心拒了：为什么。
    pub fn open(&mut self) -> Result<(), String> {
        let _ = self.call("venue.plugins", json!({"venue": VENUE, "on": [PLUGIN]}));
        let mut params =
            json!({"venue": VENUE, "kind": "group", "images": false, "sandbox": false});
        if !self.persona.is_empty() {
            params["persona"] = self.persona.clone().into();
        }
        if !self.preset.is_empty() {
            params["preset"] = self.preset.clone().into();
        }
        let opened = self
            .call("venue.session", params)
            .map_err(|error| format!("venue.session: {error}"))?;
        let session = opened["session"].as_str().unwrap_or_default().to_string();
        if opened["created"] == true {
            self.call(
                "session.note",
                json!({"session": session, "facts": [{"kind": "voice", "text": words::INTRO}]}),
            )
            .map_err(|error| format!("session.note: {error}"))?;
        }
        let subscribed = self
            .call("subscribe", json!({"stream": "events", "session": session}))
            .map_err(|error| format!("subscribe: {error}"))?;
        *lock(&self.shared.persona) = subscribed["persona"].as_str().map(str::to_string);
        lock(&self.shared.turns).follow(&session);
        *lock(&self.shared.session) = Some(session.clone());
        self.lines.clear();
        self.journal.note("open", json!({"session": session}));
        Ok(())
    }

    /// 平台上的身份：主人是 `talk:owner`，别人是 `talk:<写法>`。
    fn identity(&self, speaker: &str) -> String {
        if lock(&self.shared.owner).as_deref() == Some(speaker) {
            OWNER.to_string()
        } else {
            format!("talk:{speaker}")
        }
    }

    /// 记成旁听；会话没了的重开一次、重发一次。
    fn record(&mut self, id: String, line: &Line) {
        self.sent += 1;
        let external = self.identity(&line.speaker);
        let name = written(line);
        let msg = format!("{}-{}", self.stamp, self.sent);
        let params = |session: &str| {
            json!({"session": session, "text": line.text, "as": {"external": external},
                   "venue": {"msg": msg, "ambient": true, "name": name}})
        };
        let Some(session) = self.session() else {
            return;
        };
        let mut sent = self.call("session.send", params(&session));
        if let Err(error) = &sent
            && gone(error)
            && self.open().is_ok()
            && let Some(session) = self.session()
        {
            sent = self.call("session.send", params(&session));
        }
        let Some(seq) = sent.ok().and_then(|answer| answer["events"][0].as_u64()) else {
            return;
        };
        self.lines.push_back((id, seq, name));
        while self.lines.len() > LINES_MAX {
            self.lines.pop_front();
        }
    }

    /// 行号换成序号（没记上的跳过），连同最后一行的说话人。
    fn seqs(&self, ids: &[String]) -> (Vec<u64>, Option<String>) {
        let mut seqs = Vec::new();
        let mut speaker = None;
        for id in ids {
            if let Some((_, seq, who)) = self.lines.iter().find(|(line, ..)| line == id) {
                seqs.push(*seq);
                speaker = Some(who.clone());
            }
        }
        (seqs, speaker)
    }

    /// 开始一轮：有行可回的回这几行、带上当前情况；没有的只记当前情况那一句作为事实（它开始这一轮）。
    fn start(&mut self, start: &Start) {
        let round = start.round;
        let Some(session) = self.session() else {
            self.shared.think(Thought::Ended { round });
            return;
        };
        let (seqs, speaker) = self.seqs(&start.lines);
        let tail = words::tail(start, speaker.as_deref(), &[]);
        let params = if seqs.is_empty() {
            let Some(fact) = tail else {
                self.shared.think(Thought::Ended { round });
                return;
            };
            lock(&self.shared.turns).expect_facts(round);
            json!({"session": session, "facts": [{"kind": "voice", "text": fact}]})
        } else {
            lock(&self.shared.turns).expect(round, seqs.clone(), true);
            let mut params = json!({"session": session, "to": seqs});
            if let Some(tail) = tail {
                params["tail"] = tail.into();
            }
            params
        };
        if let Err(error) = self.call("session.respond", params) {
            lock(&self.shared.turns).forget(round);
            self.shared.think(Thought::Ended { round });
            if gone(&error) {
                let _ = self.open();
            }
        }
    }

    /// 并进正在跑的一轮（不带 `tail`：核心留着这一轮原来那一句）。
    fn merge(&mut self, round: u64, ids: &[String]) {
        let (seqs, _) = self.seqs(ids);
        let Some(session) = self.session() else {
            return;
        };
        if seqs.is_empty() {
            return;
        }
        lock(&self.shared.turns).expect(round, seqs.clone(), false);
        if self
            .call("session.respond", json!({"session": session, "to": seqs}))
            .is_err()
        {
            lock(&self.shared.turns).forget(round);
        }
    }

    /// 打断（排着的留着；已经结束了的回 `not_running`，照样记听到了哪里）。
    fn interrupt(&mut self, _round: u64, heard: &Heard) {
        let Some(session) = self.session() else {
            return;
        };
        let _ = self.call(
            "session.interrupt",
            json!({"session": session, "queued": "keep"}),
        );
        self.note(&words::interrupted(heard));
    }

    /// 记一块事实。
    fn note(&mut self, text: &str) {
        if let Some(session) = self.session() {
            let _ = self.call(
                "session.note",
                json!({"session": session, "facts": [{"kind": "voice", "text": text}]}),
            );
        }
    }
}

/// 这一行的说话人在会话里怎么写：认人的把握是「可能」的，名字后面加 `?`（例如 `阿明?`）；认不出的照旧是 `?`。
fn written(line: &Line) -> String {
    if line.confidence == Confidence::Likely && !line.speaker.ends_with('?') {
        format!("{}?", line.speaker)
    } else {
        line.speaker.clone()
    }
}

#[cfg(test)]
mod tests;
