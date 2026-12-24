//! 停下和开播的先后（从 `runtime.rs` 拆出来的，施工 LV-81）。

use std::sync::{Mutex, PoisonError};

/// 心脏叫了几次停、嘴的线程正在播的那一段是第几次停以后排的。锁只在读写这两个数时拿着。
#[derive(Default)]
pub(super) struct Gate {
    state: Mutex<(u64, Option<u64>)>,
}

impl Gate {
    fn with<R>(&self, f: impl FnOnce(&mut (u64, Option<u64>)) -> R) -> R {
        f(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// 心脏叫了一次停。
    pub(super) fn stopped(&self) {
        self.with(|state| state.0 += 1);
    }

    /// 嘴的线程要开始播一段排的时候停了 `stops` 次的：之后又停过的不播（交回 `false`）。
    pub(super) fn arm(&self, stops: u64) -> bool {
        self.with(|state| {
            let fresh = state.0 == stops;
            state.1 = fresh.then_some(stops);
            fresh
        })
    }

    /// 嘴的线程播完了。
    pub(super) fn disarm(&self) {
        self.with(|state| state.1 = None);
    }

    /// 嘴的线程在播一段停下以前排的。
    pub(super) fn stale(&self) -> bool {
        self.with(|state| state.1.is_some_and(|armed| armed != state.0))
    }
}
