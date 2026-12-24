//! 给场景的调用方推字幕用的事件（施工 LV-9 第二节「调用的一方提供方法 `event`」）：引擎的记录里挑出几种（听到并记下的一句、
//! AI 的一句开始播、这一句播完或者被停、一轮的开始和结束，LV-14 加了带禁词没念的一句；LV-43 的 `round`
//! 带这一轮交给它的是哪几条文字（`seqs`），另加没回的一条 `dropped`），换成 `{"kind", …, "at"}`，经一条
//! 有上限的队列（[`QUEUE_MAX`]，
//! 满了丢最旧的）在单独的线程上 `bus.call` 到场景的 `notify` 名字的 `event` 方法，一次最多带 [`BATCH_MAX`] 条。尽力而为：
//! 对方出错、超时只记一笔，引擎的心脏只往队列里放，不等。没有场景、场景没给 `notify` 的时候不推。

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use miyu_ext::Core;
use serde_json::{Value, json};
use voice_engine::{Entry, RoundState};

use crate::host::desk::Shared;
use crate::host::journal::Journal;

/// 排着推的事件最多几条。
pub const QUEUE_MAX: usize = 256;
/// 一次 `bus.call` 最多带几条。
pub const BATCH_MAX: usize = 32;
/// 等对方回多久。
const WAIT: Duration = Duration::from_secs(10);

/// 引擎的一条记录换成字幕用的事件；不是那几种的交回 `None`。`at` 是 Unix 毫秒。
#[must_use]
pub fn event(entry: &Entry, at: u64) -> Option<Value> {
    let mut event = match entry {
        Entry::Judged {
            speaker,
            text,
            named,
            pressed,
            ..
        } => {
            // 不判断是对谁说的（施工 LV-91）：叫了名字、按了键的照旧是 `ai`。
            let to = if *named || *pressed { "ai" } else { "unsure" };
            json!({"kind": "heard", "speaker": speaker, "text": text, "to": to})
        }
        Entry::Saying {
            round,
            id,
            text,
            duration,
        } => {
            json!({"kind": "saying", "round": round, "id": id, "text": text, "duration_ms": duration})
        }
        Entry::Said {
            round,
            id,
            finished,
        } => {
            let outcome = if *finished { "finished" } else { "stopped" };
            json!({"kind": "said", "round": round, "id": id, "outcome": outcome})
        }
        // 被人声打断、停下但留着的一句（施工 LV-47）：之后同一个 `id` 会再来一次 `saying`。
        Entry::Held { round, id } => {
            json!({"kind": "said", "round": round, "id": id, "outcome": "held"})
        }
        // 带了禁词没念的一句（施工 LV-14）：不带字。
        Entry::Withheld { round, id, .. } => json!({"kind": "withheld", "round": round, "id": id}),
        Entry::Round { round, state } => {
            let state = match state {
                RoundState::Started => "started",
                RoundState::Ended => "ended",
                RoundState::Interrupted => "interrupted",
                RoundState::Silent => "silent",
            };
            json!({"kind": "round", "round": round, "state": state})
        }
        _ => return None,
    };
    event["at"] = at.into();
    Some(event)
}

#[derive(Default)]
struct Queue {
    /// 推给谁（`notify` 的名字）和事件。
    items: VecDeque<(String, Value)>,
    /// 满了丢了几条，还没记。
    dropped: usize,
}

/// 推事件的队列。
#[derive(Default)]
pub struct Notifier {
    shared: Arc<Shared>,
    queue: Mutex<Queue>,
    arrived: Condvar,
}

impl Notifier {
    /// 推给 `shared` 里现在的场景。
    #[must_use]
    pub fn new(shared: Arc<Shared>) -> Notifier {
        Notifier {
            shared,
            ..Notifier::default()
        }
    }

    /// 收引擎的一条记录：有场景、场景给了 `notify`、是那几种的，排上。不等。`round` 事件带上这一轮交给它的是哪几条文字
    /// （`seqs`，施工 LV-43）；唤醒词对话里听到的都是对它说的。
    pub fn entry(&self, entry: &Entry, at: u64) {
        let Some(mut event) = event(entry, at) else {
            return;
        };
        if let Entry::Round { round, .. } = entry {
            event["seqs"] = json!(self.shared.seqs_of(*round));
        }
        if matches!(entry, Entry::Judged { .. }) && self.shared.talk() {
            event["to"] = "ai".into();
        }
        if let Some(listener) = self.shared.listener.get() {
            listener(&event);
        }
        self.push(event);
    }

    /// 排上一条事件（没有 `at` 的补上现在）：有场景、场景给了 `notify` 的才排。不等。`dropped`（施工 LV-43）经它推。
    pub fn push(&self, mut event: Value) {
        let target = self
            .shared
            .scene
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .and_then(|scene| scene.notify.clone());
        let Some(target) = target else {
            return;
        };
        if event.get("at").is_none() {
            event["at"] = crate::host::desk::now_ms().into();
        }
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        while queue.items.len() >= QUEUE_MAX {
            queue.items.pop_front();
            queue.dropped += 1;
        }
        queue.items.push_back((target, event));
        self.arrived.notify_all();
    }

    /// 等着、取下一批：同一个名字、最多 [`BATCH_MAX`] 条，连同满了丢掉的条数。
    pub fn next(&self) -> (String, Vec<Value>, usize) {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some((target, _)) = queue.items.front() {
                let target = target.clone();
                let mut batch = Vec::new();
                while batch.len() < BATCH_MAX
                    && queue.items.front().is_some_and(|(to, _)| *to == target)
                {
                    if let Some((_, event)) = queue.items.pop_front() {
                        batch.push(event);
                    }
                }
                let dropped = std::mem::take(&mut queue.dropped);
                return (target, batch, dropped);
            }
            queue = self
                .arrived
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// 推事件的线程（跟着进程一直跑）：一批批 `bus.call`，出错、丢了的只记一笔。
    pub fn run(&self, core: &Core, journal: &Journal) {
        loop {
            let (target, events, dropped) = self.next();
            if dropped > 0 {
                journal.note("notify", json!({"dropped": dropped}));
            }
            let params = json!({"name": target, "method": "event", "params": {"events": events}});
            if let Err(error) = core.call_within("bus.call", params, WAIT) {
                journal.note(
                    "notify",
                    json!({"to": target, "reason": error.reason, "message": error.message}),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests;
