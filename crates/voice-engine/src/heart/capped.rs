//! 一轮说够了（施工 LV-23）：场控在一句播完、还没交出下一句时交 `Capped`（带这一轮说了多少毫秒），紧接着是「打断这一轮」。
//! 这时叫头脑收住（[`crate::Brain::cancel`]），排在场控里的、还在流水线上的句子照常告诉头脑没说出来，再记一笔
//! [`crate::Entry::Capped`]（没念的有几句）。主人直接说的轮（[`crate::Thought::Direct`]）告诉了场控，场控不收它。
//!
//! 施工 LV-43 起原来在这里的「一轮光调工具、一直不说话时把它收住」的闸（施工 LV-19）拿掉了：宿主不再把工具开始、回来交给
//! 引擎（写的时候进了工具调用就让出场，让出场以后乱转由宿主管）。

use super::Heart;

impl Heart {
    /// 场控说打断的这一轮是不是刚说够了的那一轮（施工 LV-23）：是的话交回它说了多少毫秒。
    pub(super) fn capping(&mut self, round: u64) -> Option<u64> {
        self.capped
            .take_if(|(of, _)| *of == round)
            .map(|(_, spoken)| spoken)
    }
}
