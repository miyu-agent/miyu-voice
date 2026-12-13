//! 语音会话开、换、重开（从 `service.rs` 挪出来，那边快到 500 行了）：照现在的人格、预设找回或者另开（施工 VO-44），人格、
//! 预设改了等这一场对话完了另开；手里的会话被核心删了（主人在终端、网页里删了语音会话，核心回 `session_not_found`），丢掉它、
//! 照现在的人格和预设再找一次、这一句重发（施工 VO-54，原来一直报「会话不存在」，要重启助手才好）。

use std::sync::atomic::Ordering;
use std::sync::{Arc, PoisonError};

use miyu_ext::Core;

use super::Service;
use crate::choice::Choice;
use crate::conversation::{self, Conversation};
use crate::notify::{Notice, Step};

impl Service {
    /// 人格、预设改过、现在没在对话：另开会话（另开线程，不耽误收麦、配置推送）。
    pub(super) fn session_between_conversations(self: &Arc<Service>, core: &Core) {
        let talking = self.switches.open.load(Ordering::SeqCst)
            || self
                .conversation()
                .is_some_and(|conversation| conversation.window_open());
        if !talking && self.reopen_session.swap(false, Ordering::SeqCst) {
            let service = Arc::clone(self);
            let core = core.clone();
            std::thread::spawn(move || service.open_session(&core));
        }
    }

    /// 照现在的人格、预设找回或者另开语音会话：和上一次照着开的（[`Choice::load`]）不一样的另开一个（`fresh`）。开好的换上、
    /// 记下，原来的退订；开不了的说一声，原来的接着用。
    pub(super) fn open_session(&self, core: &Core) {
        let _one = self.opening.lock().unwrap_or_else(PoisonError::into_inner);
        let choice = self.settings().choice;
        let last = self
            .applied
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .or_else(|| self.state.as_deref().map(Choice::load))
            .unwrap_or_default();
        let fresh = choice != last;
        if !fresh && self.conversation().is_some() {
            return;
        }
        if let Err(why) = self.replace_session(core, choice, fresh) {
            eprintln!("miyu-voice-assistant: {why}");
            self.notifier.show(Notice::Trouble(Step::Sending, why));
        }
    }

    /// 听到的一句交给她（施工 VO-54）：核心说手里这个会话没有了的，照现在的人格、预设再找一次（不 `fresh`：核心找回这个场所
    /// 还在的，或者新造一个），这一句重发一次。重开、重发还不成的交回为什么，不再试（下一句再说）；别的拒法照原样交回。
    ///
    /// # Errors
    ///
    /// 核心拒了这一句，或者会话没了又重开不成：给人看的原因。
    pub(super) fn say(
        &self,
        core: &Core,
        conversation: &Arc<Conversation>,
        text: &str,
    ) -> Result<(), String> {
        let sent = |conversation: &Conversation| {
            conversation
                .say(core, text)
                .map_err(|error| (conversation::gone(&error), format!("session.send: {error}")))
        };
        match sent(conversation) {
            Err((true, why)) => {
                eprintln!("miyu-voice-assistant: {why}; opening the voice session again");
                let again = self.reopen(core, conversation)?;
                sent(&again).map_err(|(_, why)| why)
            }
            done => done.map_err(|(_, why)| why),
        }
    }

    /// 手里的会话 `lost` 没了：照现在的人格、预设走 [`Service::replace_session`]（不 `fresh`）。别的线程已经换过了的（认字的这一句
    /// 排在它后面）直接用换上的那个，不再开。
    fn reopen(&self, core: &Core, lost: &Arc<Conversation>) -> Result<Arc<Conversation>, String> {
        let _one = self.opening.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(now) = self.conversation()
            && !Arc::ptr_eq(&now, lost)
        {
            return Ok(now);
        }
        self.replace_session(core, self.settings().choice, false)
    }

    /// 开、换会话共用的一条路（[`Conversation::open`]：场所插件、记「这一场是念出来的」、订阅、通知署名、念的线程）：开好的
    /// 换上、记下照哪一份开的，原来的退订、放掉（它念的两个线程等它的最后一个把手放下就收）。调的一方拿着 `opening`。
    fn replace_session(
        &self,
        core: &Core,
        choice: Choice,
        fresh: bool,
    ) -> Result<Arc<Conversation>, String> {
        let conversation = Conversation::open(
            core,
            &choice,
            fresh,
            &self.switches,
            &self.notifier,
            &self.speaker,
        )?;
        if let Some(Err(why)) = self.state.as_deref().map(|dir| choice.save(dir)) {
            eprintln!("miyu-voice-assistant: {why}");
        }
        *self.applied.lock().unwrap_or_else(PoisonError::into_inner) = Some(choice);
        let old = self
            .conversation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(Arc::clone(&conversation));
        if let Some(old) = old {
            old.unsubscribe(core);
        }
        Ok(conversation)
    }
}
