//! 几个线程共用的（施工 LV-43）：会话、人格、主人是谁、在写的回答（一把锁）、交引擎的口子、推字幕的、往调核心的那一头排事、
//! 场景、每一轮回的是哪几条文字。

use std::collections::VecDeque;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::SyncSender;
use std::sync::{Mutex, OnceLock, PoisonError};

use serde_json::{Value, json};

use super::{Scene, Work};
use crate::host::engine::{EngineSide, kind};
use crate::host::home::Home;
use crate::host::model::SessionModel;
use crate::host::writing::{Do, In, Writing};

/// 字幕事件另交给的那一个（施工 LV-55）。
pub type Listener = Box<dyn Fn(&Value) + Send + Sync>;

/// 认字、合成出的岔子（施工 LV-55：语音助手照它弹通知）。
#[derive(Debug, Clone)]
pub enum Hitch {
    /// 认字（`stt`）被拒了：核心回的错。
    Recognition(miyu_ext::CoreError),
    /// 合成（`tts`）被拒了：核心回的错。
    Speech(miyu_ext::CoreError),
    /// 听到的一句记不进会话（会话没了又重开不成、没批能力）：核心回的错。
    Sending(miyu_ext::CoreError),
    /// 认出来了，没把握（太短、听不清），不交给头脑。
    Unclear,
}

/// 两边共用的：会话编号、会话的人格、主人是谁、认识的人那一句、在写的回答、交引擎的口子、现在的场景。
pub struct Shared {
    /// 现在的会话（主线）。
    pub session: Mutex<Option<String>>,
    /// 会话的人格（订阅时核心交回的）：合成时带上。
    pub persona: Mutex<Option<String>>,
    /// 标着主人的人在花名册里的写法（施工 LV-33：可以有几个，也可以一个都没有）。
    pub owners: Mutex<Vec<String>>,
    /// 新造会话时跟着「回答是念出来的」记的认识的人那一句（施工 LV-33 丁）；没有要列的人是 `None`。
    pub people: Mutex<Option<String>>,
    /// 在写的回答（施工 LV-43）。
    pub writing: Mutex<Writing>,
    /// 交引擎的口子（引擎起来以后才有）。
    pub engine: OnceLock<Box<dyn EngineSide>>,
    /// 推字幕用的事件（`dropped`，施工 LV-43；推事件的那一头起来以后才有）。
    pub notice: OnceLock<Box<dyn Fn(Value) + Send + Sync>>,
    /// 往调核心的那一头排事（别的线程交回的调核心的事用）。
    pub work: OnceLock<SyncSender<Work>>,
    /// 场景里的会话没了的时候作废禁词（施工 LV-14；引擎起来以后才有）。
    pub unban: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// 现在的场景（施工 LV-9）；没有的是在宿主自己的会话里。
    pub scene: Mutex<Option<Scene>>,
    /// 场控开的一轮回的是哪几条文字（`conversation.write` 的 `seq`，施工 LV-43：字幕的 `round` 事件带上）。
    pub round_seqs: Mutex<VecDeque<(u64, Vec<u64>)>>,
    /// 宿主自己的场所（施工 LV-55）。
    pub home: Home,
    /// 引擎的记录换成的字幕事件（[`crate::host::notify::event`]）不管有没有场景都另交给它（施工 LV-55：语音助手照它开关对话窗口、
    /// 弹通知）。
    pub listener: OnceLock<Listener>,
    /// 自己的场所开着的场所插件换过的（施工 LV-55：语音助手换了听法）；没换过的照 [`Home::plugins`]。
    pub plugins: Mutex<Option<Vec<String>>>,
    /// 自己的会话照设置用哪个对话模型（施工 LV-65）；场景里的会话不归它管。
    pub model: SessionModel,
    /// 让它停过几次（按键、命令、说出来的，施工 LV-76）：语音助手照它认被人声停下以后又让它停过没有。
    pub hushes: AtomicU64,
    /// 认字、合成出了岔子另交给它（施工 LV-55）。
    pub hitch: OnceLock<Box<dyn Fn(Hitch) + Send + Sync>>,
}

impl Default for Shared {
    fn default() -> Shared {
        Shared {
            session: Mutex::default(),
            persona: Mutex::default(),
            owners: Mutex::default(),
            people: Mutex::default(),
            writing: Mutex::new(Writing::default()),
            engine: OnceLock::new(),
            notice: OnceLock::new(),
            work: OnceLock::new(),
            unban: OnceLock::new(),
            scene: Mutex::default(),
            round_seqs: Mutex::default(),
            home: Home::default(),
            listener: OnceLock::new(),
            hushes: AtomicU64::new(0),
            hitch: OnceLock::new(),
            plugins: Mutex::default(),
            model: SessionModel::default(),
        }
    }
}

impl Shared {
    /// 交给在写的回答一件事：交引擎的当场交（拿着锁），推字幕的推掉，交回要调核心的（照先后）。
    pub fn input(&self, now: u64, input: In) -> Vec<Do> {
        let mut writing = lock(&self.writing);
        let out = writing.handle(now, input);
        self.apply(out)
    }

    /// 在写的回答交回的事：交引擎的当场交（调用的一方拿着它的锁），`dropped` 推掉，交回要调核心的（照先后）。
    pub fn apply(&self, out: Vec<Do>) -> Vec<Do> {
        let mut core = Vec::new();
        for todo in out {
            match todo {
                Do::Think(thought) => self.with_engine(|engine| engine.think(thought)),
                Do::Ready { id } => self.with_engine(|engine| engine.ready(&id)),
                Do::Withdraw { id } => self.with_engine(|engine| engine.withdraw(&id)),
                Do::Follow { id, class } => {
                    self.with_engine(|engine| engine.follow(&id, kind(class)));
                }
                Do::Voice { round, text, clip } => {
                    self.with_engine(|engine| engine.voice(round, text, clip));
                }
                Do::Dropped { seq, why } => {
                    if let Some(notice) = self.notice.get() {
                        notice(
                            json!({"kind": "dropped", "seq": seq, "why": crate::host::notify::why(why)}),
                        );
                    }
                }
                other => core.push(other),
            }
        }
        core
    }

    fn with_engine(&self, act: impl FnOnce(&dyn EngineSide)) {
        if let Some(engine) = self.engine.get() {
            act(engine.as_ref());
        }
    }

    /// 别的线程交回的调核心的事排给调核心的那一头（排满了等：丢了一件开轮就少一条回答）。
    pub fn queue(&self, todos: Vec<Do>) {
        if let Some(work) = self.work.get() {
            for todo in todos {
                let _ = work.send(Work::Core(todo));
            }
        }
    }

    /// 场控的一轮回的 `conversation.write` 的序号（字幕用）。
    pub fn seqs_of(&self, round: u64) -> Vec<u64> {
        lock(&self.round_seqs)
            .iter()
            .rev()
            .find(|(of, _)| *of == round)
            .map(|(_, seqs)| seqs.clone())
            .unwrap_or_default()
    }
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 现在的 Unix 毫秒（「在写的回答」的钟）。
pub fn now_ms() -> u64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    u64::try_from(since).unwrap_or(u64::MAX)
}
