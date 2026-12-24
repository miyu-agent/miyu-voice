//! 一直在听、场景里按一下 `miyu listen`（没写 `on`、`off`，或者写 `toggle`；快捷键绑的多半是它，施工 LV-69）：
//!
//! - AI 正在播；一轮开了口、还没说完（两句之间的空隙、下一句还在合成，施工 LV-76）；或者刚被人声停下（引擎的字幕事件 `said` 的
//!   `outcome` 是 `held`）不到 [`CUT_IN`]，不管那一轮后来作废了没有：就是让它停（同 `miyu listen stop`：正在播的停下，留着的、
//!   排着的、被打断以后要再开的都作废，之后 30 秒不接普通的文字）。不打开「对它说」，开着的关掉。
//! - 别的时候（它自己说完的、还在写没出声的、停下得久了、停下以后已经让它停过的、没说过话）：打开「对它说」，照旧。
//!
//! 叫唤醒词才听的不走这里：同一个键在对话里按是结束对话（[`Service::switch`]）。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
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
    /// AI 的声音最近一次被人声停下的时刻，那时让它停过几次；自己说完了的是 `None`。
    held: Mutex<Option<(Instant, u64)>>,
    /// 开了口、还没说完的是哪一轮；被人声停下的不算。
    open: Mutex<Option<u64>>,
    /// 最后一次交给引擎的「对它说」是开还是关。引擎 15 秒没人说话会自己关掉，这里不知道：多交一次关，不碍事。
    address: AtomicBool,
}

impl Press {
    /// `round` 这一轮的一句开始播了。
    pub(super) fn saying(&self, round: Option<u64>) {
        *lock(&self.open) = round;
    }

    /// 正在播的一句停了：`held` 是被人声停下（那时让它停过几次），别的（说完了、作废了）是 `None`。
    pub(super) fn stopped(&self, held: Option<u64>) {
        if held.is_some() {
            *lock(&self.open) = None;
        }
        *lock(&self.held) = held.map(|hushes| (Instant::now(), hushes));
    }

    /// `round` 这一轮到头了。
    pub(super) fn over(&self, round: Option<u64>) {
        lock(&self.open).take_if(|open| Some(*open) == round);
    }

    /// 离它被人声停下不到 [`CUT_IN`]，那以后没有让它停过。
    fn just_held(&self, hushes: u64) -> bool {
        lock(&self.held).is_some_and(|(since, before)| since.elapsed() < CUT_IN && before == hushes)
    }

    /// 只给测试用：当成它是 `ago` 以前被停下的。
    #[cfg(test)]
    pub(super) fn held_before(&self, ago: Duration) {
        let mut held = lock(&self.held);
        *held = held.and_then(|(_, hushes)| Some((Instant::now().checked_sub(ago)?, hushes)));
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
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
        let speaking =
            self.switches.speaking.load(Ordering::SeqCst) || lock(&self.press.open).is_some();
        if !speaking && !self.press.just_held(self.host.hushes()) {
            return Ok(None);
        }
        self.host.hush()?;
        *lock(&self.press.open) = None;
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
