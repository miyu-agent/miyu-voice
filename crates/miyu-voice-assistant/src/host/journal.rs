//! 记录（施工 LV-5 第二节丁）：一行一条 JSON，写进这个包的状态目录的 `talk.log`；到了 [`FILE_MAX`] 就把它改名成
//! `talk.log.1`（原来的 `.1` 被换掉）、另起一个，所以只留最近的两个。最近几条另在内存里留着给 `miyu listen status` 看。
//! 引擎的记录（[`voice_engine::Entry`]）照它的调试写法记成一个字段。

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use voice_engine::{Entry, Log};
use voice_turn::Event;

use crate::host::desk::{Shared, Unanswered, lock, now_ms};
use crate::host::notify::Notifier;

/// 一个记录文件最大多少字节：1 MiB。
pub const FILE_MAX: u64 = 1024 * 1024;
/// 内存里留最近几条。
pub const RECENT_MAX: usize = 8;
/// 记录文件的名字。
pub const FILE: &str = "talk.log";

struct State {
    written: u64,
    recent: VecDeque<String>,
}

/// 记录。没有状态目录时只留在内存里。
pub struct Journal {
    path: Option<PathBuf>,
    max: u64,
    state: Mutex<State>,
}

impl Journal {
    /// 写进目录 `dir`（没有的只留在内存里）。
    #[must_use]
    pub fn new(dir: Option<&Path>) -> Journal {
        Journal::with_limit(dir, FILE_MAX)
    }

    /// 同 [`Journal::new`]，一个文件最大 `max` 字节。
    #[must_use]
    pub fn with_limit(dir: Option<&Path>, max: u64) -> Journal {
        let path = dir.map(|dir| dir.join(FILE));
        let written = path
            .as_deref()
            .and_then(|path| std::fs::metadata(path).ok())
            .map_or(0, |meta| meta.len());
        Journal {
            path,
            max,
            state: Mutex::new(State {
                written,
                recent: VecDeque::new(),
            }),
        }
    }

    /// 记一条：`kind` 是哪一类，`fields` 的各项并进这一行（不是对象的放进 `value`）。
    pub fn note(&self, kind: &str, fields: Value) {
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        let mut line = json!({"at": u64::try_from(at).unwrap_or(u64::MAX), "kind": kind});
        match fields {
            Value::Object(map) => {
                for (key, value) in map {
                    line[key] = value;
                }
            }
            Value::Null => {}
            other => line["value"] = other,
        }
        let text = line.to_string();
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.recent.push_back(text.clone());
        while state.recent.len() > RECENT_MAX {
            state.recent.pop_front();
        }
        let Some(path) = &self.path else {
            return;
        };
        let size = u64::try_from(text.len() + 1).unwrap_or(u64::MAX);
        if state.written > 0 && state.written.saturating_add(size) > self.max {
            let _ = std::fs::rename(path, path.with_extension("log.1"));
            state.written = 0;
        }
        let wrote = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut file| writeln!(file, "{text}"));
        if wrote.is_ok() {
            state.written = state.written.saturating_add(size);
        }
    }

    /// 最近几条（旧的在前）。
    #[must_use]
    pub fn recent(&self) -> Vec<String> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .recent
            .iter()
            .cloned()
            .collect()
    }
}

/// 交给引擎的记录：记进记录，字幕用的那几种另交给推事件的队列（施工 LV-9）。引擎紧接着要丢掉的内容是因为什么，也从这里认。
pub struct EngineLog {
    journal: Arc<Journal>,
    notifier: Arc<Notifier>,
    shared: Arc<Shared>,
}

impl EngineLog {
    /// 记进 `journal`、交给 `notifier`。
    #[must_use]
    pub fn new(journal: Arc<Journal>, notifier: Arc<Notifier>, shared: Arc<Shared>) -> EngineLog {
        EngineLog {
            journal,
            notifier,
            shared,
        }
    }

    fn turn(&self, event: &Event) {
        let dropping = match event {
            Event::Stop | Event::Heard { stop: true, .. } => {
                self.shared.hushes.fetch_add(1, Ordering::SeqCst);
                Unanswered::Stopped
            }
            Event::Scene => Unanswered::Switched,
            _ => Unanswered::Late,
        };
        *lock(&self.shared.dropping) = dropping;
    }
}

impl Log for EngineLog {
    fn record(&mut self, entry: &Entry) {
        self.journal
            .note("engine", json!({"entry": format!("{entry:?}")}));
        if let Entry::Turn { event, .. } = entry {
            self.turn(event);
        }
        self.notifier.entry(entry, now_ms());
    }
}

#[cfg(test)]
mod tests;
