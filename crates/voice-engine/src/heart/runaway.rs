//! 一轮光调工具、一直不说话时把它收住（施工 LV-19）。
//!
//! 数的是「这一轮里连着几次模型的回答只有工具调用、没有任何要说的句子」。一次回答里的几个工具调用是一批：头一个「开始用
//! 工具」到来时（开始以前的半句已经切成句子交出去了）数这一次回答；这一批的工具回来以前再来的「开始用工具」是同一次回答。
//! 交过一句要说的话（合成的、被禁词拿掉的、朗读工具交来的语音）清零，并且下一批工具所在的那次回答不算只有工具。
//!
//! 数到 [`crate::EngineConfig::runaway`]、这一轮不是主人直接对它说的（[`crate::Thought::Direct`]）：记一笔
//! [`crate::Entry::Runaway`]，交给场控「收住这一轮」（`voice_floor::Event::Cancel`）。场控走打断的路交回「打断这一轮」，
//! 这时叫头脑的是 [`crate::Brain::cancel`]（没有人打断它，不记「听到了哪里」），没说出来的句子照常告诉头脑。场控那边已经
//! 没有这一轮了（例如等工具太久、当作结束了）的，自己收住。
//!
//! 一轮说够了（施工 LV-23）：场控在一句播完、还没交出下一句时交 `Capped`（带这一轮说了多少毫秒），紧接着是「打断这一轮」。
//! 这时同样叫头脑收住（[`crate::Brain::cancel`]），排在场控里的、还在流水线上的句子照常告诉头脑没说出来，再记一笔
//! [`crate::Entry::Capped`]（没念的有几句）。主人直接说的轮（[`crate::Thought::Direct`]）告诉了场控，场控不收它。

use voice_floor::Event;

use super::Heart;
use crate::Entry;

/// 一轮的闸。
#[derive(Debug, Default)]
pub(super) struct Gate {
    /// 主人直接对它说的轮：不收。
    pub(super) direct: bool,
    /// 连着几次回答只有工具调用。
    steps: u32,
    /// 上一批工具开始以后交过要说的句子。
    spoke: bool,
    /// 有一批工具开始了、还没有回来。
    open: bool,
}

impl Gate {
    /// 交了一句要说的话。
    pub(super) fn spoke(&mut self) {
        self.steps = 0;
        self.spoke = true;
    }

    /// 工具回来了：下一次「开始用工具」是新的一次回答。
    pub(super) fn returned(&mut self) {
        self.open = false;
    }

    /// 开始用工具：新的一次回答、里面没有要说的句子的，数一次。到了 `limit` 并且不是主人直接说的轮，交回数到了几。
    fn started(&mut self, limit: u32) -> Option<u32> {
        if self.open {
            return None;
        }
        self.open = true;
        if std::mem::take(&mut self.spoke) {
            return None;
        }
        self.steps = self.steps.saturating_add(1);
        (!self.direct && self.steps >= limit.max(1)).then_some(self.steps)
    }
}

impl Heart {
    /// 这一轮开始用工具（开始以前的半句已经交出去了）：数到了就收住这一轮，交回 `true`（这一件不再排上流水线）。
    pub(super) fn tool_started(&mut self, round: u64) -> bool {
        let limit = self.config.runaway;
        let Some(steps) = self
            .speech
            .as_mut()
            .filter(|speech| speech.round == round)
            .and_then(|speech| speech.gate.started(limit))
        else {
            return false;
        };
        self.log.record(&Entry::Runaway { round, steps });
        self.runaway = Some(round);
        self.feed_floor(Event::Cancel { round });
        if self.runaway.take().is_some() {
            // 场控没有打断它（那边已经没有这一轮了）：自己收住。
            self.brain.cancel(round);
            if let Some(speech) = self.speech.take_if(|speech| speech.round == round) {
                let unsaid = self.drain(speech);
                self.unsaid_merged(round, unsaid);
            }
        }
        true
    }

    /// 场控说打断的这一轮是不是正在收住的那一轮（是的话叫头脑收住，不是打断）。
    pub(super) fn cancelling(&mut self, round: u64) -> bool {
        self.runaway.take_if(|of| *of == round).is_some()
    }

    /// 场控说打断的这一轮是不是刚说够了的那一轮（施工 LV-23）：是的话交回它说了多少毫秒。
    pub(super) fn capping(&mut self, round: u64) -> Option<u64> {
        self.capped
            .take_if(|(of, _)| *of == round)
            .map(|(_, spoken)| spoken)
    }
}
