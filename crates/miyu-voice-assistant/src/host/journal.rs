//! 记录（施工 LV-5 第二节丁）：一行一条 JSON，写进这个包的状态目录的 `talk.log`；到了 [`FILE_MAX`] 就把它改名成
//! `talk.log.1`（原来的 `.1` 被换掉）、另起一个，所以只留最近的两个。最近几条另在内存里留着给 `miyu listen status` 看。
//! 引擎的记录（[`voice_engine::Entry`]）照它的调试写法记成一个字段。

use std::collections::VecDeque;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::{Value, json};
use voice_engine::{Entry, Log, RoundState};

use crate::host::desk::Work;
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

/// 记着几句开始播了的句子、几轮播完了的句子。
const PLAYED_MAX: usize = 64;

/// 交给引擎的记录：记进记录，字幕用的那几种另交给推事件的队列（施工 LV-9）。施工 LV-43 起另把每一轮完整播完的句子（照
/// `Saying` 的原文、`Said {finished}`）记着，一轮到头（`Round` 的结束、它选择不说、被打断）时连同它们交给调核心的那一头
/// （[`Work::Over`]），和头脑的事进同一条队、先后不乱。
pub struct EngineLog {
    journal: Arc<Journal>,
    notifier: Arc<Notifier>,
    work: Option<SyncSender<Work>>,
    /// 开始播了的句子：轮、编号、原文。
    saying: VecDeque<(u64, u64, String)>,
    /// 每一轮完整播完的句子的原文。
    played: VecDeque<(u64, Vec<String>)>,
}

impl EngineLog {
    /// 记进 `journal`、交给 `notifier`；`work` 是调核心的那一头（没有的不报一轮到头）。
    #[must_use]
    pub fn new(
        journal: Arc<Journal>,
        notifier: Arc<Notifier>,
        work: Option<SyncSender<Work>>,
    ) -> EngineLog {
        EngineLog {
            journal,
            notifier,
            work,
            saying: VecDeque::new(),
            played: VecDeque::new(),
        }
    }

    /// 播完了的一句记到它那一轮下面。
    fn finished(&mut self, round: u64, id: u64) {
        let Some(text) = self
            .saying
            .iter()
            .find(|(of, said, _)| *of == round && *said == id)
            .map(|(_, _, text)| text.clone())
        else {
            return;
        };
        if let Some((_, texts)) = self.played.iter_mut().find(|(of, _)| *of == round) {
            texts.push(text);
            return;
        }
        self.played.push_back((round, vec![text]));
        while self.played.len() > PLAYED_MAX {
            self.played.pop_front();
        }
    }

    /// 一轮到头：连同它完整播完的句子交给调核心的那一头。
    fn over(&mut self, round: u64, cut: bool) {
        let played = self
            .played
            .iter()
            .position(|(of, _)| *of == round)
            .and_then(|at| self.played.remove(at))
            .map(|(_, texts)| texts)
            .unwrap_or_default();
        self.saying.retain(|(of, _, _)| *of != round);
        if let Some(work) = &self.work
            && work.try_send(Work::Over { round, cut, played }).is_err()
        {
            self.journal
                .note("desk", json!({"dropped": "over", "round": round}));
        }
    }
}

impl Log for EngineLog {
    fn record(&mut self, entry: &Entry) {
        self.journal
            .note("engine", json!({"entry": format!("{entry:?}")}));
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        self.notifier
            .entry(entry, u64::try_from(at).unwrap_or(u64::MAX));
        match entry {
            Entry::Saying {
                round, id, text, ..
            } => {
                self.saying.push_back((*round, *id, text.clone()));
                while self.saying.len() > PLAYED_MAX {
                    self.saying.pop_front();
                }
            }
            Entry::Said {
                round,
                id,
                finished: true,
            } => self.finished(*round, *id),
            Entry::Round { round, state } if *state != RoundState::Started => {
                self.over(*round, *state == RoundState::Interrupted);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
