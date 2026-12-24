//! 交给引擎的头脑（[`TalkBrain`]）：在心脏的线程上马上回（行号自己发），把要调核心的事排进一条队列，由 [`super::Desk`]
//! 照先后做。

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{SyncSender, TrySendError};

use serde_json::json;
use voice_engine::{Brain, Heard, Line};
use voice_floor::Start;

use super::{STARTS_MAX, Shared, Work, lock, now_ms};
use crate::host::journal::Journal;
use crate::host::writing::{Do, In};

/// 交给引擎的头脑：马上回，事情排给 [`super::Desk`]。
pub struct TalkBrain {
    work: SyncSender<Work>,
    next: u64,
    journal: Arc<Journal>,
    shared: Arc<Shared>,
    /// 场控请写的每一个单位合了哪几条（施工 LV-70）：它的后续的字幕也带上这几条。
    invited: VecDeque<Vec<String>>,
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
            invited: VecDeque::new(),
        }
    }

    /// 排一件事；交回排上了没有（没排上的记一笔）。
    fn send(&self, work: Work) -> bool {
        let Err(TrySendError::Full(work) | TrySendError::Disconnected(work)) =
            self.work.try_send(work)
        else {
            return true;
        };
        self.journal
            .note("desk", json!({"dropped": format!("{work:?}")}));
        false
    }

    /// 排不上的「请写、收回、不回了」（施工 LV-70）：丢了的话那几条文字会一直卡着，所以当场交给在写的回答。
    fn settle(&self, input: In) {
        for todo in self.shared.input(now_ms(), input) {
            self.send(Work::Core(todo));
        }
    }

    /// 这一轮回的是哪几条文字的序号：请写时合在一起的，后续也是那几条（施工 LV-70）。
    fn seqs(&self, lines: &[String]) -> Vec<u64> {
        let mut seqs = Vec::new();
        for line in lines {
            let unit = line.split('+').next().unwrap_or_default();
            let whole = self
                .invited
                .iter()
                .rev()
                .find(|ids| line.contains('+') && ids.first().is_some_and(|id| id == unit));
            for seq in text_seqs(whole.map_or(std::slice::from_ref(line), Vec::as_slice)) {
                if !seqs.contains(&seq) {
                    seqs.push(seq);
                }
            }
        }
        seqs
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
        // 记在引擎记下「这一轮开始了」以前（同一个线程上紧接着），字幕的 `round started` 就带得上。被打断以后再开的（施工
        // LV-76）带被打断的那一轮的几条：直播包照旧认得回的是谁。
        let texts = start.cut.map_or_else(
            || self.seqs(&start.lines),
            |round| self.shared.seqs_of(round),
        );
        let mut seqs = lock(&self.shared.round_seqs);
        seqs.push_back((start.round, texts));
        while seqs.len() > STARTS_MAX {
            seqs.pop_front();
        }
        drop(seqs);
        self.send(Work::Start(start.clone()));
    }

    fn merge(&mut self, round: u64, lines: &[String], quiet: bool) {
        self.send(Work::Merge {
            round,
            lines: lines.to_vec(),
            quiet,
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

    fn invite(&mut self, ids: &[String]) {
        self.invited.push_back(ids.to_vec());
        while self.invited.len() > STARTS_MAX {
            self.invited.pop_front();
        }
        if !self.send(Work::Invite { ids: ids.to_vec() }) {
            // 没有人会写：这几条不回了，单位也撤掉，不然场控一直等它。
            self.settle(In::Late { ids: ids.to_vec() });
            if let Some(id) = ids.first() {
                self.shared.apply(vec![Do::Withdraw { id: id.clone() }]);
            }
        }
    }

    fn recall(&mut self, id: &str) {
        if !self.send(Work::Recall { id: id.to_string() }) {
            self.settle(In::Recall { id: id.to_string() });
        }
    }

    fn late(&mut self, ids: &[String]) {
        if !self.send(Work::Late { ids: ids.to_vec() }) {
            self.settle(In::Late { ids: ids.to_vec() });
        }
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
