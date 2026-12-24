//! 运行时的线程之间用的队列：有上限，满了丢最旧的并数着丢了几件（由心脏的线程取走记一笔）；没有重量的不丢。锁只在放、取的那一下拿着，
//! 从来不拿着锁去调别的东西。

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// 有上限的队列。东西照 `weigh` 称重，合起来不超过 `limit`（最新的一件比 `limit` 还重的照样留着）。
pub(crate) struct Bounded<T> {
    state: Mutex<State<T>>,
    ready: Condvar,
    limit: usize,
    weigh: fn(&T) -> usize,
}

struct State<T> {
    items: VecDeque<T>,
    weight: usize,
    dropped: usize,
    closed: bool,
}

/// 取的结果。
#[derive(Debug, PartialEq)]
pub(crate) enum Got<T> {
    /// 取到一件。
    Item(T),
    /// 等到了时限还没有。
    Timeout,
    /// 关了。
    Closed,
}

/// 一件算一份。
pub(crate) fn one<T>(_: &T) -> usize {
    1
}

impl<T> Bounded<T> {
    pub(crate) fn new(limit: usize, weigh: fn(&T) -> usize) -> Bounded<T> {
        Bounded {
            state: Mutex::new(State {
                items: VecDeque::new(),
                weight: 0,
                dropped: 0,
                closed: false,
            }),
            ready: Condvar::new(),
            limit: limit.max(1),
            weigh,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 放一件，不等。满了丢最旧的有重量的。关了的交回 `false`。
    pub(crate) fn send(&self, item: T) -> bool {
        let mut state = self.lock();
        if state.closed {
            return false;
        }
        state.weight += (self.weigh)(&item);
        state.items.push_back(item);
        while state.weight > self.limit {
            let older = state.items.len() - 1;
            let mut older = state.items.iter().take(older);
            let Some(at) = older.position(|item| (self.weigh)(item) > 0) else {
                break;
            };
            if let Some(old) = state.items.remove(at) {
                state.weight -= (self.weigh)(&old);
                state.dropped += 1;
            }
        }
        drop(state);
        self.ready.notify_one();
        true
    }

    /// 取一件：没有的等着，最多等 `timeout`（`None` 是一直等）。关了以后剩下的不再交出去。
    pub(crate) fn recv(&self, timeout: Option<Duration>) -> Got<T> {
        let deadline = timeout.map(|timeout| Instant::now() + timeout);
        let mut state = self.lock();
        loop {
            if state.closed {
                return Got::Closed;
            }
            if let Some(item) = state.items.pop_front() {
                state.weight -= (self.weigh)(&item);
                return Got::Item(item);
            }
            if let Some(deadline) = deadline {
                let now = Instant::now();
                if now >= deadline {
                    return Got::Timeout;
                }
                state = self
                    .ready
                    .wait_timeout(state, deadline - now)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            } else {
                state = self
                    .ready
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        }
    }

    /// 只留下 `keep` 说要的。
    pub(crate) fn retain(&self, keep: impl FnMut(&T) -> bool) {
        let mut state = self.lock();
        state.items.retain(keep);
        let weigh = self.weigh;
        state.weight = state.items.iter().map(weigh).sum();
    }

    /// 关掉：等着的都醒过来拿到「关了」，以后放的不收。
    pub(crate) fn close(&self) {
        let mut state = self.lock();
        state.closed = true;
        state.items.clear();
        state.weight = 0;
        drop(state);
        self.ready.notify_all();
    }

    /// 丢了几件（取走以后清零）。
    pub(crate) fn take_dropped(&self) -> usize {
        std::mem::take(&mut self.lock().dropped)
    }

    /// 现在有多重。
    #[cfg(test)]
    pub(crate) fn weight(&self) -> usize {
        self.lock().weight
    }
}

#[cfg(test)]
mod tests;
