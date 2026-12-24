//! 用这个宿主的一方给的选项和它要的几个口子（施工 LV-55）：宿主自己的测试照旧自己收音、用自己的方法；语音助手自己收音（唤醒词的门、
//! 回声消除、把麦克风让给听写都在它那里），把声音经 [`Service::feed`] 交进来，照字幕事件（[`Service::listen`]）开关对话窗口、
//! 弹通知，照会话推来的事件（[`Service::watch`]）看这一轮出没出错。

use voice_common::speaker::Speaker;

use super::{EventHook, Service};
use crate::host::capture;
use crate::host::desk::lock;
use crate::host::home::Home;

/// 谁在用这个宿主、怎么用。
pub struct Options {
    /// 配置键的前缀（同清单 `[package] prefix`）。
    pub prefix: String,
    /// 宿主自己的场所。
    pub home: Home,
    /// 念回答的音箱（语音助手的让回声消除旁听）。
    pub speaker: Speaker,
    /// 宿主自己收音（只喂端到端测试的录音时开）；关着的由调用的一方经 [`Service::feed`] 交声音（语音助手）。
    pub capture: bool,
    /// 登记宿主自己的 `talk`（「对它说」的开关）、`microphones`（语音助手不用：它自己登记 `listen`、`microphones`）。
    pub own_methods: bool,
}

impl Options {
    /// 群场所（[`Home::group`]）、宿主自己收音：宿主自己的测试用。
    #[must_use]
    pub fn group() -> Options {
        Options {
            prefix: crate::host::settings::PREFIX.to_string(),
            home: Home::group(),
            speaker: Speaker::default(),
            capture: true,
            own_methods: true,
        }
    }
}

impl Service {
    /// 交一块 16 kHz 单声道的声音给引擎（登记声纹时照旧抄一份、引擎听到静音）。引擎还没起来的丢掉。
    pub fn feed(&self, block: Vec<f32>) {
        if let Some(handle) = self.handle.get() {
            capture::deliver(handle, &self.tap, block);
        }
    }

    /// 引擎的记录换成的字幕事件，不管有没有场景都交给 `listener`（只能设一次）。
    pub fn listen(&self, listener: crate::host::desk::Listener) {
        let _ = self.shared.listener.set(listener);
    }

    /// 会话推来的每一条事件另交给 `hook`（只能设一次）。
    pub fn watch(&self, hook: EventHook) {
        let _ = self.events.set(hook);
    }

    /// 现在的会话（主线）。
    #[must_use]
    pub fn session(&self) -> Option<String> {
        lock(&self.shared.session).clone()
    }

    /// 现在在不在场景里（别的包交来的会话，例如直播间）。
    #[must_use]
    pub fn in_scene(&self) -> bool {
        lock(&self.shared.scene).is_some()
    }

    /// 现在会话的人格（订阅时核心交回的）。
    #[must_use]
    pub fn persona(&self) -> Option<String> {
        lock(&self.shared.persona).clone()
    }

    /// 认字、合成出的岔子交给 `hitch`（只能设一次）。
    pub fn hitches(&self, hitch: Box<dyn Fn(crate::host::desk::Hitch) + Send + Sync>) {
        let _ = self.shared.hitch.set(hitch);
    }

    /// 换建会话用的人格、预设，`fresh` 的另开一个新会话换上（施工 LV-55，语音助手的设置当场生效）。
    pub fn choose(&self, persona: String, preset: String, fresh: bool) {
        if let Some(work) = self.work.get() {
            let _ = work.try_send(crate::host::desk::Work::Choose {
                persona,
                preset,
                fresh,
            });
        }
    }

    /// 设置里的对话模型改了（施工 LV-65）：排给调核心的那一头当场设上，这里不等。会话还没开的不用管，开的时候照设置。
    pub fn model_changed(&self) {
        if let Some(work) = self.work.get() {
            let _ = work.try_send(crate::host::desk::Work::Model);
        }
    }

    /// 换自己的场所开着的场所插件（以后开会话时照它报；现在就要生效的由调用的一方自己调 `venue.plugins`）。
    pub fn set_plugins(&self, plugins: Vec<String>) {
        *lock(&self.shared.plugins) = Some(plugins);
    }

    /// 只给测试用：当成已经开好了会话 `session`（不连核心、不起引擎）。
    #[doc(hidden)]
    pub fn pretend_session(&self, session: &str) {
        *lock(&self.shared.session) = Some(session.to_string());
    }

    /// 只给测试用：当成别的包交来了场景（会话 `session`，场所 `live:test`），`None` 是回到自己的会话（不连核心、不起引擎）。
    #[doc(hidden)]
    pub fn pretend_scene(&self, session: Option<&str>) {
        *lock(&self.shared.scene) = session.map(|session| crate::host::desk::Scene {
            venue: "live:test".to_string(),
            session: session.to_string(),
            owner: "live:owner".to_string(),
            notify: None,
            from: None,
            banned: 0,
        });
    }

    /// 只给测试用：当成引擎已经起来了，之后的控制都交给 `handle`（不下模型、不连核心）。
    #[doc(hidden)]
    pub fn pretend_engine(&self, handle: voice_engine::Handle) {
        let _ = self.handle.set(handle);
    }

    /// 麦克风的状态（施工 LV-68）：收麦在语音助手自己那一头做，它照实写进来，`status` 报。
    #[must_use]
    pub fn mic(&self) -> &crate::host::MicStatus {
        &self.mic
    }

    /// 引擎起来了没有。
    #[must_use]
    pub fn running(&self) -> bool {
        self.handle.get().is_some()
    }
}
