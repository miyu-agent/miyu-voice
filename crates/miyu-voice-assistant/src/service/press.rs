//! 一直在听、场景里按一下 `miyu listen`（没写 `on`、`off`，或者写 `toggle`；快捷键绑的多半是它，施工 LV-69）：
//!
//! - AI 正在播，或者刚被人声停下、留着等人说完（引擎的字幕事件 `said` 的 `outcome` 是 `held`）不到 [`CUT_IN`]：就是让它停
//!   （同 `miyu listen stop`：正在播的停下，留着的、排着的作废，之后 30 秒不接普通的文字）。不打开「对它说」，开着的关掉。
//! - 别的时候（它自己说完的、停下得久了、没说过话）：打开「对它说」，照旧。
//!
//! 叫唤醒词才听的不走这里：同一个键在对话里按是结束对话（[`Service::switch`]）。

use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use miyu_ext::MethodError;
use serde_json::{Value, json};
use voice_engine::Control;

use super::Service;

/// AI 的声音被人声停下以后多久以内按一下还算让它停：3 秒。
pub const CUT_IN: Duration = Duration::from_secs(3);

/// 按一下是什么意思要看的两样。
#[derive(Default)]
pub struct Press {
    /// AI 的声音最近一次被人声停下、留着的时刻；自己说完了、作废了的是 `None`。
    held: Mutex<Option<Instant>>,
    /// 最后一次交给引擎的「对它说」是开还是关。引擎 15 秒没人说话会自己关掉，这里不知道：多交一次关，不碍事。
    address: AtomicBool,
}

impl Press {
    /// 正在播的一句停了：`held` 是被人声停下、留着，别的（说完了、作废了）不算。
    pub(super) fn stopped(&self, held: bool) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = held.then(Instant::now);
    }

    /// 离它被人声停下、留着不到 [`CUT_IN`]。
    fn just_held(&self) -> bool {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some_and(|since| since.elapsed() < CUT_IN)
    }

    /// 只给测试用：当成它是 `ago` 以前被停下的。
    #[cfg(test)]
    pub(super) fn held_before(&self, ago: Duration) {
        *self.held.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now().checked_sub(ago);
    }
}

impl Service {
    /// 交引擎「对它说」开或者关，记下交的是哪一个。引擎还没起来的不管。
    pub(crate) fn address(&self, on: bool) {
        if self.host.control(Control::Address(on)).is_ok() {
            self.press.address.store(on, Ordering::SeqCst);
        }
    }

    /// 一直在听、场景里按了一下：该让它停的停下，交回给命令的回答；不该停的是 `None`（接着打开「对它说」）。
    pub(super) fn cut_in(&self, language: &str) -> Result<Option<Value>, MethodError> {
        if !self.switches.speaking.load(Ordering::SeqCst) && !self.press.just_held() {
            return Ok(None);
        }
        self.host.hush()?;
        self.press.stopped(false);
        if self.press.address.load(Ordering::SeqCst) {
            self.address(false);
        }
        Ok(Some(
            json!({"stopped": true, "listening": false, "text": stopped_text(language)}),
        ))
    }
}

/// 按一下让它停了以后命令印的那一句，照人的语言（`zh`、`ja`，别的用英语）。
#[must_use]
pub fn stopped_text(language: &str) -> &'static str {
    match language {
        "zh" => "已停下",
        "ja" => "停止しました",
        _ => "stopped",
    }
}
