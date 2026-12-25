//! 账上记的一段人声、一轮。

use std::collections::BTreeSet;

use crate::RECOGNISE_MS;

/// 一段人声：什么时候结束的，有没有结果。
#[derive(Default)]
pub(super) struct Voice {
    pub(super) since: u64,
    pub(super) ended: Option<u64>,
    pub(super) known: bool,
}

impl Voice {
    /// 还在说，或者还在等它认出来。
    pub(super) fn counts(&self, now: u64) -> bool {
        let waiting = |ended| !self.known && now < ended + RECOGNISE_MS;
        self.ended.is_none_or(waiting)
    }
}

/// 一轮有过的事。
#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Is {
    /// 念过它写的。
    Said,
    /// 外面开的：接过来的可能是念到一半的，只记听到的话。
    Foreign,
    /// 用过工具。
    Working,
    /// 写好过一句。
    Written,
    /// 不会再写了。
    Over,
    /// 要回的不全是人说的话（规则 2）。
    Kept,
    /// 听到了该作废它的话：不许再念。
    Void,
    /// 还在写的时候写好过一句，念没念都算（规则 7）。
    Wrote,
    /// 不听它写的了：打断了，或者没并进去。
    Shut,
    /// 写好了没念就打断的，因为想的时候听到了话（规则 2）。
    Behind,
    /// 出错了：头一次的不念、等一等重来，再错的照念，都不看想的时候听到过什么（规则 8）。
    Failed,
    /// 做的时候写好的作废了，还没有新的话并进去：它不知道没念。
    Deaf,
    /// 它听到了新的话、或者没有作废过，自己选择不说。
    Silent,
}

#[derive(Default)]
pub(super) struct Round {
    pub(super) items: Vec<u64>,
    /// 第几件事的时候开的。
    pub(super) order: u64,
    /// 并进来了的话。
    pub(super) joined: BTreeSet<u64>,
    pub(super) is: BTreeSet<Is>,
    /// 想的时候听到、留给下一轮的话。
    pub(super) later: BTreeSet<u64>,
    /// 完整念完的。
    pub(super) read: String,
}

impl Round {
    /// 还在想：没念过，也没有在用工具。
    pub(super) fn is_thinking(&self) -> bool {
        let working = self.is.contains(&Is::Working) && !self.is.contains(&Is::Over);
        !working && !self.is.contains(&Is::Said)
    }

    /// 念的、做的时候作废的才算「没念完再交」；还没开口就重新想的另外数。
    pub(super) fn began(&self) -> bool {
        let is = [Is::Said, Is::Working, Is::Foreign];
        is.iter().any(|one| self.is.contains(one))
    }

    /// 该开口了：写好了、没作废、没有在等什么。
    pub(super) fn is_ready(&self) -> bool {
        let waits = [
            Is::Said,
            Is::Void,
            Is::Shut,
            Is::Failed,
            Is::Foreign,
            Is::Working,
        ];
        self.is.contains(&Is::Written) && waits.iter().all(|one| !self.is.contains(one))
    }
}
