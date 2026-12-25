//! 交给引擎的头脑（[`TalkBrain`]）：在心脏的线程上马上回（编号自己发），把要调核心的事排进一条队列，由 [`super::Desk`]
//! 照先后做。

use std::sync::Arc;
use std::sync::mpsc::Sender;

use voice_engine::{Brain, Heard, Line};
use voice_turn::Outcome;

use super::{ROUNDS_MAX, SPOKEN, Shared, Unanswered, Work, lock};

/// 交给引擎的头脑：马上回，事情排给 [`super::Desk`]。
pub struct TalkBrain {
    work: Sender<Work>,
    next: u64,
    shared: Arc<Shared>,
}

impl TalkBrain {
    /// 往 `work` 里排事；每一轮交给它的是哪几条文字记进 `shared`（字幕用，施工 LV-43）。
    #[must_use]
    pub fn new(work: Sender<Work>, shared: Arc<Shared>) -> TalkBrain {
        TalkBrain {
            work,
            next: SPOKEN,
            shared,
        }
    }

    /// 排一件事；只有那一头已经不在了才排不上。
    fn send(&self, work: Work) -> bool {
        self.work.send(work).is_ok()
    }
}

impl Brain for TalkBrain {
    fn record(&mut self, line: &Line) -> u64 {
        self.next += 1;
        let line = line.clone();
        self.send(Work::Record {
            id: self.next,
            line,
        });
        self.next
    }

    fn open(
        &mut self,
        round: u64,
        items: &[u64],
        _owner: bool,
        names: &[String],
        unheard: &[u64],
    ) -> bool {
        // 字幕只说是哪几条文字：它们的编号就是序号。
        let texts = items.iter().copied().filter(|id| *id < SPOKEN).collect();
        let mut seqs = lock(&self.shared.round_seqs);
        seqs.push_back((round, texts));
        while seqs.len() > ROUNDS_MAX {
            seqs.pop_front();
        }
        drop(seqs);
        self.send(Work::Begin {
            round,
            items: items.to_vec(),
            names: names.to_vec(),
            unheard: unheard.to_vec(),
        })
    }

    fn interrupt(&mut self, round: u64) {
        self.send(Work::Interrupt { round });
    }

    fn join(&mut self, round: u64, id: u64) -> bool {
        self.send(Work::Join { round, id })
    }

    fn settle(&mut self, id: u64, outcome: Outcome) {
        let lost = match outcome {
            Outcome::Answered => None,
            Outcome::Silent => Some(Unanswered::Silent),
            Outcome::Dropped => Some(*lock(&self.shared.dropping)),
        };
        self.send(Work::Settle { id, lost });
    }

    fn cut(&mut self, _round: u64, heard: Option<&Heard>, unsaid: &[String], lost: &[String]) {
        self.send(Work::Cut {
            heard: heard.cloned(),
            unsaid: unsaid.to_vec(),
            lost: lost.to_vec(),
        });
    }

    /// 主人的名字：「认识的人」里标了主人的（和说话人的标签一样写）；主人私聊里谁说的都算主人。
    fn owners(&self) -> Option<Vec<String>> {
        (!self.shared.private()).then(|| lock(&self.shared.owners).clone())
    }
}
