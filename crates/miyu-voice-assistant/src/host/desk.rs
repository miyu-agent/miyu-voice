//! 调核心的那一层（施工 LV-5 第二节乙、LV-9、LV-43）：引擎在心脏的线程上叫 [`TalkBrain`]，它马上回（行号自己发），把要调核心的事
//! 排进一条队列；[`Desk`] 在自己的一个线程上照先后做。
//!
//! 会话：平台 `talk`，场所 `talk:local`，群，沙盒关掉，不显示图片（`venue.session`）。新造的会话记一次「回答是念出来的」
//! （[`crate::host::words::INTRO`]），有要告诉 AI 的认识的人时同一次跟着记那一句（[`crate::host::words::PEOPLE`]，kind `people`，施工 LV-33
//! 丁）。听到的每一句记成旁听（`session.send` 带 `as`、`venue.msg`、`ambient: true`），身份是 `talk:owner`（标着主人的任何一个人）
//! 或者 `talk:<花名册里的写法>`；认人的把握是「可能」的，名字后面加 `?`（施工 LV-6），身份不加。会话被删了（`session_not_found`）
//! 重开一个、这一句重发一次（施工 VO-54）。
//!
//! 场景（施工 LV-9，`scene.rs`）：别的包经总线把一个 `live` 的场所会话交过来，场所、会话、主人的身份、别人身份的前缀作为一组
//! （[`Place`]）一起换。文字参与者的一行（`T<序号>`）由交进来的那一方记进会话，这里只把行号和序号对上（[`Work::Text`]）。
//!
//! 施工 LV-43 起开轮、打断都由「在写的回答」（[`crate::host::writing`]，在 [`Shared::writing`] 里，一把锁）决定：头脑的事、引擎的
//! 一轮结束、调核心的结果、钟（每秒一次）交给它（`rounds.rs`），它交回的事里交引擎的在锁里当场交（[`Shared::apply`]），调核心的
//! 照先后做（`core.rs`），做完把结果再交回去；做的时候生出来的排在自己的一条队里先做。

pub(crate) mod brain;
mod core;
mod rounds;
mod scene;
mod shared;
mod standing;

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;

use miyu_ext::{Core, CoreError, MethodError};
use serde_json::{Value, json};
use voice_engine::{Heard, LINES_MAX, Line};
use voice_floor::{Start, To};
use voice_hear::Confidence;

use crate::host::journal::Journal;
use crate::host::writing::{Do, In};

pub use brain::TalkBrain;
pub use scene::{Scene, SceneRequest};
pub(crate) use shared::lock;
pub use shared::{Hitch, Listener, Shared, now_ms};

use crate::host::home::Home;

/// 排着要调核心的事最多几件；满了丢新来的、记一笔（引擎的心脏不能等）。
pub const QUEUE_MAX: usize = 256;
/// 记着哪些会话里记过「回答是念出来的」。
const NOTED_MAX: usize = 64;
/// 记着几轮的当前情况（开轮时写 `tail` 用）、几轮的回的序号（字幕用）。
const STARTS_MAX: usize = 64;
/// 钟：多久交一次 `Tick`。
const TICK: Duration = Duration::from_secs(1);

/// 要调核心的一件事。
#[derive(Debug, Clone)]
pub enum Work {
    /// 开会话（起来时、会话没了时）。
    Open,
    /// 认识的人改了（施工 LV-55 接核心 KF-1）：核心认常驻事实的，人名那一句当场换掉（`standing.rs`）。
    People,
    /// 设置里的对话模型改了（施工 LV-65，`standing.rs`）。
    Model,
    /// 换建会话用的人格、预设（施工 LV-55：语音助手的设置改了），`fresh` 的另开一个新会话、换上（不在场景里时）。
    Choose {
        /// 人格，空的照核心的默认。
        persona: String,
        /// 预设，空的照核心的默认。
        preset: String,
        /// 不找回已有的，另开一个。
        fresh: bool,
    },
    /// 记一行台本，`id` 是交给引擎的行号。
    Record {
        /// 行号。
        id: String,
        /// 这一行。
        line: Line,
    },
    /// 场控开了一轮。
    Start(Start),
    /// 场控请写这几条文字的回答（施工 LV-70）。
    Invite {
        /// 行号。
        ids: Vec<String>,
    },
    /// 场控收回请了的一个单位（施工 LV-70）。
    Recall {
        /// 单位的编号。
        id: String,
    },
    /// 场控说这几条文字不回了（施工 LV-70）。
    Late {
        /// 行号。
        ids: Vec<String>,
    },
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
    /// 收住一轮（施工 LV-23：说够了）。
    Cancel {
        /// 哪一轮。
        round: u64,
    },
    /// 有人口头让它停（施工 LV-47 乙）：引擎已经停了，在写的回答照「让它停」收拾。
    Hushed,
    /// 没说出来的句子。
    Unsaid {
        /// 哪一轮。
        round: u64,
        /// 这几句。
        texts: Vec<String>,
    },
    /// 引擎记下一轮到头了（施工 LV-43，`journal.rs` 的 `EngineLog`）：正常结束、它选择不说、被打断（打断的「听到了哪里」由
    /// [`Work::Interrupt`] 交）。
    Over {
        /// 哪一轮。
        round: u64,
        /// 被打断的（含收住的）。
        cut: bool,
    },
    /// 打开、换、关掉场景（施工 LV-9）；做完把结果交回 `reply`。
    Scene {
        /// 要做什么。
        request: SceneRequest,
        /// 结果交到哪里。
        reply: SyncSender<Result<(), MethodError>>,
    },
    /// 文字参与者的一行（施工 LV-9）：已经由交进来的一方记进了会话，序号是 `seq`；行号 `id` 交给了引擎。
    Text {
        /// 行号（`T<序号>`）。
        id: String,
        /// 会话里的序号。
        seq: u64,
        /// 发的人。
        from: String,
        /// 付费的：致谢里必须说到的词（补上名字时用）。
        words: Vec<String>,
    },
    /// 「在写的回答」在别的线程上交回的、要调核心的一件事（施工 LV-43）。
    Core(Do),
}

/// 一组一起换的：场所、主人的身份、别人身份的前缀（场所的平台）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// 场所编号。
    pub venue: String,
    /// 主人在这个场所里的身份。
    pub owner: String,
    /// 别人的身份是 `<前缀>:<写法>`。
    pub prefix: String,
}

impl Place {
    /// 宿主自己的场所（施工 LV-55：照 [`Home`]）。
    #[must_use]
    pub fn home(home: &Home) -> Place {
        Place {
            venue: home.venue.clone(),
            owner: home.owner.clone(),
            prefix: home.platform.clone(),
        }
    }
}

/// 记进会话的一行：行号、序号、说话人的写法、付费的词。
#[derive(Debug, Clone)]
struct Booked {
    id: String,
    seq: u64,
    name: String,
    words: Vec<String>,
    /// 声音认出来的主人、把握「确定」、判断是「对 AI 说」（施工 LV-12：回它的轮可以担保 `direct`）。
    direct: bool,
}

/// 场控开的一轮开轮时要的：当前情况、回的最后一行的说话人、付费的词（写 `tail` 用）。
#[derive(Debug, Clone)]
struct Begun {
    start: Start,
    speaker: Option<String>,
    words: Vec<String>,
}

/// 照先后调核心的那一个。
pub struct Desk {
    core: Core,
    shared: Arc<Shared>,
    journal: Arc<Journal>,
    /// 建会话时带的人格、预设（空的不带）。
    persona: String,
    preset: String,
    /// 现在的场所。
    place: Place,
    /// 行号 → 会话里的序号、说话人。
    lines: VecDeque<Booked>,
    /// 场控开的轮的当前情况（开轮时写 `tail`）。
    begun: VecDeque<(u64, Begun)>,
    /// 收住了的轮（引擎接着报的那一轮到头算收住，不算打断）。
    cancelled: BTreeSet<u64>,
    /// 记过「回答是念出来的」的会话。
    noted: VecDeque<String>,
    /// 核心认不认常驻的事实（施工 LV-55 接核心 KF-1，`standing.rs`）：没试过的是 `None`。
    keep: Option<bool>,
    /// 带 `keep` 记过说明的会话（核心压缩、清空以后自己补回来，不用再记）。
    kept: VecDeque<String>,
    /// 平台消息编号的前缀（这个进程起来的时刻）和序号。
    stamp: u128,
    sent: u64,
    /// 自己做的时候生出来的调核心的事（先做，不经有上限的通道）。
    local: VecDeque<Do>,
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
        let place = Place::home(&shared.home);
        Desk {
            core,
            shared,
            journal,
            persona,
            preset,
            place,
            lines: VecDeque::new(),
            begun: VecDeque::new(),
            cancelled: BTreeSet::new(),
            noted: VecDeque::new(),
            keep: None,
            kept: VecDeque::new(),
            stamp,
            sent: 0,
            local: VecDeque::new(),
        }
    }

    /// 一件件做，直到排事的一头都丢掉了；隔一秒交一次钟。
    pub fn run(mut self, work: &Receiver<Work>) {
        let mut ticked = std::time::Instant::now();
        loop {
            match work.recv_timeout(TICK) {
                Ok(next) => self.handle(next),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if ticked.elapsed() >= TICK {
                ticked = std::time::Instant::now();
                self.feed(In::Tick);
            }
        }
    }

    /// 做一件，连同它生出来的调核心的事。
    pub fn handle(&mut self, work: Work) {
        match work {
            Work::Open => {
                if let Err(why) = self.open() {
                    self.journal.note("open", json!({"error": why}));
                }
            }
            Work::Choose {
                persona,
                preset,
                fresh,
            } => self.choose(persona, preset, fresh),
            Work::People => self.people_changed(),
            Work::Model => self.model_changed(),
            Work::Record { id, line } => self.record(id, &line),
            Work::Start(start) => self.start(start),
            Work::Merge { round, lines } => self.merge(round, &lines),
            Work::Invite { ids } => {
                self.journal.note("invite", json!({"ids": ids}));
                self.feed(In::Invite { ids });
            }
            Work::Recall { id } => {
                self.journal.note("recall", json!({"id": id}));
                self.feed(In::Recall { id });
            }
            Work::Late { ids } => {
                self.journal.note("late", json!({"ids": ids}));
                self.feed(In::Late { ids });
            }
            Work::Interrupt { round, heard } => self.interrupt(round, heard),
            Work::Cancel { round } => {
                self.cancelled.insert(round);
            }
            Work::Unsaid { round, texts } => self.feed(In::Unsaid { round, texts }),
            Work::Hushed => {
                self.journal.note("hush", json!({"by": "voice"}));
                self.shared.hushes.fetch_add(1, Ordering::SeqCst);
                self.feed(In::Hush);
            }
            Work::Over { round, cut } => self.over(round, cut),
            Work::Scene { request, reply } => {
                let _ = reply.try_send(self.scene(request));
            }
            Work::Text {
                id,
                seq,
                from,
                words,
            } => self.book(Booked {
                id,
                seq,
                name: from,
                words,
                direct: false,
            }),
            Work::Core(todo) => self.local.push_back(todo),
        }
        while let Some(todo) = self.local.pop_front() {
            self.core_do(todo);
        }
    }

    /// 交给在写的回答一件事，它交回的调核心的事排进自己的队。
    fn feed(&mut self, input: In) {
        let core = self.shared.input(now_ms(), input);
        self.local.extend(core);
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

    /// 打开（找回或者造）宿主自己的场所的会话，订阅它。
    ///
    /// # Errors
    ///
    /// 核心拒了：为什么。
    pub fn open(&mut self) -> Result<(), String> {
        self.open_with(false)
    }

    /// 是不是标着主人的人（施工 LV-33）。
    fn is_owner(&self, speaker: &str) -> bool {
        lock(&self.shared.owners)
            .iter()
            .any(|owner| owner == speaker)
    }

    /// 换到 `place` 的会话 `session`：在写的回答跟着换（以前的全部收掉，施工 LV-43），行号的表清空。
    fn switch(&mut self, place: Place, session: &str) {
        *lock(&self.shared.session) = Some(session.to_string());
        self.place = place;
        self.lines.clear();
        self.feed(In::Switch {
            main: Some(session.to_string()),
        });
    }

    /// 平台上的身份：主人是这个场所里主人的身份，别人是 `<前缀>:<写法>`。
    fn identity(&self, speaker: &str) -> String {
        // 主人私聊（施工 LV-55）：只有主人一个对方，谁说的都照主人记。
        let private = self.shared.home.private && self.place.venue == self.shared.home.venue;
        if private || self.is_owner(speaker) {
            self.place.owner.clone()
        } else {
            format!("{}:{speaker}", self.place.prefix)
        }
    }

    /// 记成旁听；会话没了的重开一次、重发一次（场景里的会话没了：回到自己的会话，这一句不重发）。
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
        {
            if lock(&self.shared.scene).is_some() {
                self.lost_scene();
                return;
            }
            if self.open().is_ok()
                && let Some(session) = self.session()
            {
                sent = self.call("session.send", params(&session));
            }
        }
        let sent = match sent {
            Ok(answer) => answer,
            Err(error) => {
                // 交不给 AI（施工 LV-55：语音助手照它弹「交不给 Miyu」）。
                if let Some(hitch) = self.shared.hitch.get() {
                    hitch(Hitch::Sending(error));
                }
                return;
            }
        };
        let Some(seq) = sent["events"][0].as_u64() else {
            return;
        };
        let direct = self.is_owner(&line.speaker)
            && line.confidence == Confidence::Sure
            && line.to == To::Ai;
        self.book(Booked {
            id,
            seq,
            name,
            words: Vec::new(),
            direct,
        });
    }

    /// 行号和序号对上。
    fn book(&mut self, booked: Booked) {
        self.lines.push_back(booked);
        while self.lines.len() > LINES_MAX {
            self.lines.pop_front();
        }
    }

    /// 行号换成序号（没记上的跳过），连同最后一行的说话人、这几行付费的词。
    fn seqs(&self, ids: &[String]) -> (Vec<u64>, Option<String>, Vec<String>) {
        let mut seqs = Vec::new();
        let mut speaker = None;
        let mut words = Vec::new();
        for id in ids {
            if let Some(booked) = self.lines.iter().find(|booked| booked.id == *id) {
                seqs.push(booked.seq);
                speaker = Some(booked.name.clone());
                words.extend(booked.words.iter().cloned());
            }
        }
        (seqs, speaker, words)
    }

    /// 记下 `session` 里记过「回答是念出来的」。
    fn noted(&mut self, session: &str) {
        self.noted.push_back(session.to_string());
        while self.noted.len() > NOTED_MAX {
            self.noted.pop_front();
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
