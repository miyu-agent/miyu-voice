//! 交给引擎的头脑（[`TalkBrain`]）：在心脏的线程上马上回（行号自己发），把要调核心的事排进一条队列，由 [`super::Desk`]
//! 照先后做。

use std::sync::Arc;
use std::sync::mpsc::{SyncSender, TrySendError};

use serde_json::json;
use voice_engine::{Brain, Heard, Line};
use voice_floor::Start;

use super::{STARTS_MAX, Shared, Work, lock};
use crate::host::journal::Journal;

/// 交给引擎的头脑：马上回，事情排给 [`super::Desk`]。
pub struct TalkBrain {
    work: SyncSender<Work>,
    next: u64,
    journal: Arc<Journal>,
    shared: Arc<Shared>,
}

impl TalkBrain {
    /// 往 `work` 里排事；场控开的每一轮回的是哪几条文字记进 `shared`（字幕用，施工 LV-43）。
    #[must_use]
    pub fn new(work: SyncSender<Work>, journal: Arc<Journal>, shared: Arc<Shared>) -> TalkBrain {
        TalkBrain {
            work,
            next: 0,
            journal,
            shared,
        }
    }

    fn send(&self, work: Work) {
        if let Err(TrySendError::Full(work) | TrySendError::Disconnected(work)) =
            self.work.try_send(work)
        {
            self.journal
                .note("desk", json!({"dropped": format!("{work:?}")}));
        }
    }
}

impl Brain for TalkBrain {
    fn record(&mut self, line: &Line) -> String {
        self.next += 1;
        let id = format!("L{}", self.next);
        self.send(Work::Record {
            id: id.clone(),
            line: line.clone(),
        });
        id
    }

    fn start(&mut self, start: &Start) {
        // 记在引擎记下「这一轮开始了」以前（同一个线程上紧接着），字幕的 `round started` 就带得上。
        let mut seqs = lock(&self.shared.round_seqs);
        seqs.push_back((start.round, text_seqs(&start.lines)));
        while seqs.len() > STARTS_MAX {
            seqs.pop_front();
        }
        drop(seqs);
        self.send(Work::Start(start.clone()));
    }

    fn merge(&mut self, round: u64, lines: &[String]) {
        self.send(Work::Merge {
            round,
            lines: lines.to_vec(),
        });
    }

    fn interrupt(&mut self, round: u64, heard: &Heard) {
        self.send(Work::Interrupt {
            round,
            heard: heard.clone(),
        });
    }

    fn cancel(&mut self, round: u64) {
        self.send(Work::Cancel { round });
    }

    fn unsaid(&mut self, round: u64, texts: &[String]) {
        self.send(Work::Unsaid {
            round,
            texts: texts.to_vec(),
        });
    }

    /// 有人口头让它停（施工 LV-47 乙）：引擎已经停了，在写的回答照「让它停」收拾（调核心的那一头做）。
    fn hushed(&mut self) {
        self.send(Work::Hushed);
    }

    /// 主人的名字：「认识的人」里标了主人的（和说话人的标签一样写）。
    fn owners(&self) -> Vec<String> {
        lock(&self.shared.owners).clone()
    }
}

/// 行号里文字的序号：`T<序号>`、后续 `T<序号>+<n>`（施工 LV-37）；语音的行、场控开的轮、外来的轮的不算。
#[must_use]
pub fn text_seqs(lines: &[String]) -> Vec<u64> {
    lines
        .iter()
        .filter_map(|line| {
            let rest = line.strip_prefix('T')?;
            rest.split('+').next()?.parse().ok()
        })
        .collect()
}
