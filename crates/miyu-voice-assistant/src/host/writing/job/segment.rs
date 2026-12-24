//! 一件活的一段：场控里的一个单位（施工 LV-37，LV-81 从 `job.rs` 拆出来的）。

use voice_engine::{Clip, Splitter};

/// 一段播到哪了。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::host::writing) enum Play {
    /// 还没有完整的一句。
    Held,
    /// 报好了，等场控开轮。
    Reported,
    /// 场控开了轮（场控的轮）。
    Bound(u64),
    /// 到头了、撤掉了。
    Done,
}

/// 存着的、还没交给引擎的。
#[derive(Debug, Clone, PartialEq)]
pub(in crate::host::writing) enum Item {
    Text(String),
    Voice(String, Clip),
    /// 一条回答写完了，后面的是下一条（施工 LV-81）。
    Next,
}

/// 一段在场控那边是怎么来的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Born {
    /// 文字的头一段：交文字时场控就建了，没有一句就收尾时要撤。
    Written,
    /// 后续、外来的轮的头一段：场控还没有它，报好以前先建。
    Fresh,
    /// 场控开的轮：一开始就绑着。
    Opened,
}

/// 一段：场控里的一个单位。
#[derive(Debug, Clone)]
pub(in crate::host::writing) struct Segment {
    pub(in crate::host::writing) id: String,
    pub(super) born: Born,
    pub(super) items: Vec<Item>,
    pub(super) splitter: Splitter,
    pub(in crate::host::writing) play: Play,
    /// 场控的轮（绑上过的）。
    pub(super) round: Option<u64>,
    /// 这一段不会再有字了（让出场、轮结束、收住）。
    pub(super) closed: bool,
    /// 交过 `Started` 了。
    pub(super) started: bool,
}

impl Segment {
    pub(super) fn new(id: String, born: Born) -> Segment {
        Segment {
            id,
            born,
            items: Vec::new(),
            splitter: Splitter::default(),
            play: Play::Held,
            round: None,
            closed: false,
            started: false,
        }
    }
}
