//! 交给引擎的头脑（[`TalkBrain`]）：在心脏的线程上马上回（行号自己发），把要调核心的事排进一条队列，由 [`super::Desk`]
//! 照先后做。

use std::sync::Arc;
use std::sync::mpsc::{SyncSender, TrySendError};

use serde_json::json;
use voice_engine::{Brain, Heard, Line};
use voice_floor::Start;

use super::Work;
use crate::journal::Journal;

/// 交给引擎的头脑：马上回，事情排给 [`super::Desk`]。
pub struct TalkBrain {
    work: SyncSender<Work>,
    next: u64,
    journal: Arc<Journal>,
}

impl TalkBrain {
    /// 往 `work` 里排事。
    #[must_use]
    pub fn new(work: SyncSender<Work>, journal: Arc<Journal>) -> TalkBrain {
        TalkBrain {
            work,
            next: 0,
            journal,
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
}
