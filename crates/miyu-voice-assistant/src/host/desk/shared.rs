//! 几个线程共用的（施工 LV-43）：会话、人格、主人是谁、交引擎的口子、推字幕的、往调核心的那一头排事、场景、每一轮
//! 交给它的是哪几条文字。

use std::collections::VecDeque;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock, PoisonError};

use serde_json::Value;

use super::{Scene, Unanswered, Work};
use crate::host::engine::EngineSide;
use crate::host::home::Home;
use crate::host::model::SessionModel;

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

/// 两边共用的：会话编号、会话的人格、主人是谁、认识的人那一句、交引擎的口子、现在的场景。
pub struct Shared {
    /// 现在的会话（主线）。
    pub session: Mutex<Option<String>>,
    /// 会话的人格（订阅时核心交回的）：合成时带上。
    pub persona: Mutex<Option<String>>,
    /// 标着主人的人在花名册里的写法（施工 LV-33：可以有几个，也可以一个都没有）。
    pub owners: Mutex<Vec<String>>,
    /// 新造会话时跟着「回答是念出来的」记的认识的人那一句（施工 LV-33 丁）；没有要列的人是 `None`。
    pub people: Mutex<Option<String>>,
    /// 交引擎的口子（引擎起来以后才有）。
    pub engine: OnceLock<Box<dyn EngineSide>>,
    /// 推字幕用的事件（`dropped`，施工 LV-43；推事件的那一头起来以后才有）。
    pub notice: OnceLock<Box<dyn Fn(Value) + Send + Sync>>,
    /// 往调核心的那一头排事（推送、方法、画面用）。
    pub work: OnceLock<Sender<Work>>,
    /// 场景里的会话没了的时候作废禁词（施工 LV-14；引擎起来以后才有）。
    pub unban: OnceLock<Box<dyn Fn() + Send + Sync>>,
    /// 现在的场景（施工 LV-9）；没有的是在宿主自己的会话里。
    pub scene: Mutex<Option<Scene>>,
    /// 每一轮交给它的是哪几条文字（`conversation.write` 的 `seq`，施工 LV-43：字幕的 `round` 事件带上）。
    pub round_seqs: Mutex<VecDeque<(u64, Vec<u64>)>>,
    /// 引擎正在丢掉内容的话，是因为什么（心脏的线程上先记下，紧接着就用）。
    pub dropping: Mutex<Unanswered>,
    /// 几条文字还没有结局、几轮在写（`conversation.status` 报）。
    pub load: Mutex<(usize, usize)>,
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
            dropping: Mutex::new(Unanswered::Late),
            load: Mutex::default(),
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
    /// 在主人私聊里（语音助手自己的会话，施工 LV-55）：只有主人一个对方，谁说的都照主人记。
    pub fn private(&self) -> bool {
        self.home.private && lock(&self.scene).is_none()
    }

    /// 是唤醒词对话：听到的都是对它说的，也没有给它 `stay_silent`。
    pub fn talk(&self) -> bool {
        let plugins = lock(&self.plugins);
        let plugins = plugins.as_ref().unwrap_or(&self.home.plugins);
        self.private() && !plugins.contains(&self.home.silent_plugin)
    }

    /// 引擎起来了的话交给它。
    pub fn engine(&self, act: impl FnOnce(&dyn EngineSide)) {
        if let Some(engine) = self.engine.get() {
            act(engine.as_ref());
        }
    }

    /// 推一条字幕用的事件。
    pub fn notify(&self, event: Value) {
        if let Some(notice) = self.notice.get() {
            notice(event);
        }
    }

    /// 第 `round` 轮交给它的 `conversation.write` 的序号（字幕用）。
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

/// 现在的 Unix 毫秒。
pub fn now_ms() -> u64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    u64::try_from(since).unwrap_or(u64::MAX)
}
