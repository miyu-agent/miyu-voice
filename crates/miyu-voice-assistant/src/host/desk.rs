//! 调核心的那一层（施工 LV-5 第二节乙、LV-9、LV-43）：引擎在心脏的线程上叫 [`TalkBrain`]，它马上回（编号自己发），把要调核心的事
//! 排进一条队列；[`Desk`] 在自己的一个线程上照先后做。
//!
//! 会话：平台 `talk`，场所 `talk:local`，群，沙盒关掉，不显示图片（`venue.session`）。新造的会话记一次「回答是念出来的」
//! （[`crate::host::words::INTRO`]），有要告诉 AI 的认识的人时同一次跟着记那一句（[`crate::host::words::PEOPLE`]，kind `people`，施工 LV-33
//! 丁）。听到的每一句记成旁听（`session.send` 带 `as`、`venue.msg`、`ambient: true`），身份是 `talk:owner`（标着主人的任何一个人）
//! 或者 `talk:<花名册里的写法>`；认人的把握是「可能」的，名字后面加 `?`（施工 LV-6），身份不加。会话被删了（`session_not_found`）
//! 重开一个、这一句重发一次（施工 VO-54）。
//!
//! 场景（施工 LV-9，`scene.rs`）：别的包经总线把一个 `live` 的场所会话交过来，场所、会话、主人的身份、别人身份的前缀作为一组
//! （[`Place`]）一起换。文字参与者的一行由交进来的那一方记进会话，这里只记下它是什么（[`Work::Text`]）。
//!
//! 施工 LV-91 起什么时候开轮、并进、打断由引擎（`voice-turn`）定，核心那一头的一轮照 [`crate::host::round`] 走。引擎的动作、核心推来的
//! 事件、画面、方法交来的都排进同一条队（[`Work`]），由这一个线程照先后做；`session.respond` 一回来就把结果交回去，它带来的事都做完
//! 了才取下一件。队不限长、排的一头都不等：少一条「结束了」这里就再也不开口，等的话 `miyu-ext` 收推送的那个线程、引擎的心脏
//! 都压住。钟只在队空了的时候到点，所以总在已经排着的后面。

mod book;
pub(crate) mod brain;
mod core;
mod look;
mod scene;
mod shared;
mod standing;

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use miyu_ext::{Core, CoreError, MethodError};
use serde_json::{Value, json};
use voice_engine::{Heard, Line};

use crate::host::home::Home;
use crate::host::journal::Journal;
use crate::host::round::{Do, Rounds};

use book::Booked;
pub use book::Text;
pub use brain::TalkBrain;
pub use scene::{Scene, SceneRequest};
pub(crate) use shared::lock;
pub use shared::{Hitch, Listener, Shared, now_ms};

/// 记着哪些会话里记过「回答是念出来的」。
const NOTED_MAX: usize = 64;
/// 记着几轮交给它的是哪几条（字幕用）。
const ROUNDS_MAX: usize = 64;

/// 人说的话的编号从这里往上编；比它小的是文字，编号就是它在会话里的序号。
pub const SPOKEN: u64 = 1 << 40;
/// 开了外面那一轮的一条的编号：这个数加上它的序号。
pub const OUTSIDE: u64 = 1 << 41;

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
    /// 记一行台本，`id` 是交给引擎的编号。
    Record {
        /// 编号。
        id: u64,
        /// 这一行。
        line: Line,
    },
    /// 文字参与者的一条（施工 LV-9）：已经由交进来的一方记进了会话。
    Text(Text),
    /// 引擎开了一轮。
    Begin {
        /// 哪一轮。
        round: u64,
        /// 交给它的几条。
        items: Vec<u64>,
        /// 上一次没念到、要补的名字。
        names: Vec<String>,
        /// 上一次的回答被打断、一整句都没念完的几条。
        unheard: Vec<u64>,
    },
    /// 把一句话并进一轮。
    Join {
        /// 哪一轮。
        round: u64,
        /// 哪一条。
        id: u64,
    },
    /// 打断一轮。
    Interrupt {
        /// 哪一轮。
        round: u64,
    },
    /// 一轮没念完：念到了哪里、一个字都没念的几句。
    Cut {
        /// 念到了哪里，没有停在半句上的不带。
        heard: Option<Heard>,
        /// 有人说话才没念的几句；念到了哪里的，念不出来的也在里面。
        unsaid: Vec<String>,
        /// 念不出来的几句。
        lost: Vec<String>,
    },
    /// 一条内容有结局了。
    Settle {
        /// 哪一条。
        id: u64,
        /// 没有回的是为什么；回了的没有。
        lost: Option<Unanswered>,
    },
    /// 核心推来的一条事件。
    Pushed {
        /// 哪个会话的。
        session: String,
        /// 事件。
        event: Value,
    },
    /// 画面回来了（施工 LV-79）。
    Looked {
        /// 哪一轮要的。
        round: u64,
        /// 它在会话里的序号；没有的、拿不到的是空的。
        look: Option<u64>,
    },
    /// 钟。
    Tick,
    /// 打开、换、关掉场景（施工 LV-9）；做完把结果交回 `reply`。
    Scene {
        /// 要做什么。
        request: SceneRequest,
        /// 结果交到哪里。
        reply: SyncSender<Result<(), MethodError>>,
    },
}

/// 一条内容为什么没有回。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unanswered {
    /// 模型看过了，选择不说。
    Silent,
    /// 让它停。
    Stopped,
    /// 换了会话。
    Switched,
    /// 积得太多挤掉了，或者来了几次都没有念完一整句；付费的还有几次都没有念到名字。
    Late,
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
    /// 还没有结局的每一条，照编号。
    lines: BTreeMap<u64, Booked>,
    /// 核心那一头的轮；它要做的、还没做的几件；它看的钟（毫秒，只往前走）。
    rounds: Rounds,
    todos: VecDeque<Do>,
    clock: Box<dyn Fn() -> u64 + Send>,
    /// 念到哪里、哪几句没念：攒着，开下一轮以前记。
    facts: Vec<String>,
    /// 现在的场景给得了画面（施工 LV-79）。
    looks: bool,
    /// 记过「回答是念出来的」的会话。
    noted: VecDeque<String>,
    /// 核心认不认常驻的事实（施工 LV-55 接核心 KF-1，`standing.rs`）：没试过的是 `None`。
    keep: Option<bool>,
    /// 带 `keep` 记过说明的会话（核心压缩、清空以后自己补回来，不用再记）。
    kept: VecDeque<String>,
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
        let place = Place::home(&shared.home);
        let began = Instant::now();
        Desk {
            core,
            shared,
            journal,
            persona,
            preset,
            place,
            lines: BTreeMap::new(),
            rounds: Rounds::default(),
            todos: VecDeque::new(),
            clock: Box::new(move || u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX)),
            facts: Vec::new(),
            looks: false,
            noted: VecDeque::new(),
            keep: None,
            kept: VecDeque::new(),
            stamp,
            sent: 0,
        }
    }

    /// 一件件做，直到排事的一头都丢掉了。
    pub fn run(mut self, work: &Receiver<Work>) {
        loop {
            let left = self.rounds.deadline();
            let next = match left.map(|at| at.saturating_sub((self.clock)())) {
                Some(left) => work.recv_timeout(Duration::from_millis(left)),
                None => work.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match next {
                Ok(next) => self.handle(next),
                Err(RecvTimeoutError::Timeout) => self.handle(Work::Tick),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    /// 做一件，连同它带来的事。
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
            Work::Text(text) => self.text(text),
            Work::Begin {
                round,
                items,
                names,
                unheard,
            } => self.begin(round, &items, &names, &unheard),
            Work::Join { round, id } => self.join(round, id),
            Work::Interrupt { round } => self.feed(|rounds| rounds.interrupt(round)),
            Work::Cut {
                heard,
                unsaid,
                lost,
            } => self.cut(heard.as_ref(), &unsaid, &lost),
            Work::Settle { id, lost } => self.settle(id, lost),
            Work::Pushed { session, event } => self.pushed(&session, &event),
            Work::Looked { round, look } => self.feed(|rounds| rounds.looked(round, look)),
            Work::Tick => self.feed(Rounds::tick),
            Work::Scene { request, reply } => {
                let answer = self.scene(request);
                self.carry_out();
                let _ = reply.try_send(answer);
            }
        }
        self.carry_out();
        self.count();
    }

    /// 核心那一头的轮出了一件事，它要做的几件排着。
    fn feed(&mut self, event: impl FnOnce(&mut Rounds)) {
        let todos = self.rounds.at((self.clock)(), event);
        self.todos.extend(todos);
    }

    fn carry_out(&mut self) {
        while let Some(todo) = self.todos.pop_front() {
            self.act(todo);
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

    /// 换到 `place` 的会话 `session`：手上的一轮、以前会话里的几条都不要了。
    fn switch(&mut self, place: Place, session: &str) {
        *lock(&self.shared.session) = Some(session.to_string());
        self.place = place;
        self.looks = false;
        self.facts.clear();
        for id in self.lines.keys().copied().collect::<Vec<_>>() {
            self.settle(id, Some(Unanswered::Switched));
        }
        let main = Some(session.to_string());
        self.feed(|rounds| rounds.switch(main));
    }

    /// 记下 `session` 里记过「回答是念出来的」。
    fn noted(&mut self, session: &str) {
        self.noted.push_back(session.to_string());
        while self.noted.len() > NOTED_MAX {
            self.noted.pop_front();
        }
    }
}

#[cfg(test)]
mod tests;
