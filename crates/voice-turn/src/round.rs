//! 手上的东西：内容、人声、念的一句、一轮。四个状态没有另外记，由手上有没有一轮、那一轮到了哪一步算出来。

use std::collections::VecDeque;

use crate::{NEARLY_MS, WORK_MS};

/// 在做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// 听。
    Listen,
    /// 想。
    Think,
    /// 说。
    Speak,
    /// 做。
    Work,
}

/// 一条内容在安静期里怎么算。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Quiet {
    /// 自己不能让它开始想，别的让它开始想了就一起交。
    #[default]
    Along,
    /// 能让它开始想：付费的、主人叫它名字的。
    Calls,
    /// 让它停以前就有的付费的：安静期完了才算新的。
    Held,
}

/// 一条还没有结局的内容。
#[derive(Debug, Default)]
pub(crate) struct Item {
    pub(crate) id: u64,
    /// 是主人说的。
    pub(crate) owner: bool,
    /// 是听到的一句话。
    pub(crate) spoken: bool,
    pub(crate) quiet: Quiet,
    /// 付费的，和要念到的名字。
    pub(crate) paid: Option<Vec<String>>,
    /// 付费的没念到名字，又来了几次。
    pub(crate) again: u8,
}

/// 一段人声：结束了并且有结果、或者等满了，就不再记着。
#[derive(Debug, Default)]
pub(crate) struct Voice {
    pub(crate) id: u64,
    pub(crate) since: u64,
    pub(crate) ended: Option<u64>,
    /// 认字有结果了。
    pub(crate) known: bool,
    /// 攒满过了。
    pub(crate) long: bool,
}

/// 正在念的一句。
#[derive(Debug, Default)]
pub(crate) struct Reading {
    /// 哪一轮的哪一句：念着的时候外面开了一轮，手上的就不是写它的那一轮了。
    pub(crate) line: (u64, u64),
    pub(crate) text: String,
    /// 在出声；被停下、等着再念的是假。
    pub(crate) sounding: bool,
    /// 什么时候念完；还没报过的不知道。
    pub(crate) ends: Option<u64>,
    /// 从头念过几遍。
    pub(crate) times: u8,
}

impl Reading {
    pub(crate) fn is_nearly_done(&self, now: u64) -> bool {
        self.sounding && self.ends.is_some_and(|ends| ends < now + NEARLY_MS)
    }
}

/// 手上的一轮。
#[derive(Debug, Default)]
pub(crate) struct Round {
    pub(crate) id: u64,
    pub(crate) items: Vec<Item>,
    /// 写好、还没念的。
    pub(crate) lines: VecDeque<Reading>,
    pub(crate) reading: Option<Reading>,
    /// 完整念完的几句。
    pub(crate) read: Vec<String>,
    /// 念过、写好的作废过、出过错、被打断的，要回的算回过了；不然是它选择不说。
    pub(crate) answered: bool,
    /// 什么时候开始用工具。
    pub(crate) working: Option<u64>,
    /// 外面开的。
    pub(crate) foreign: bool,
    /// 不会再写了：结束、出错、打断了。
    pub(crate) over: bool,
    /// 正在并进来、还不知道成没成的几条。
    pub(crate) joining: Vec<u64>,
}

impl Round {
    pub(crate) fn state(&self) -> State {
        if self.is_at_work() || !self.joining.is_empty() {
            State::Work
        } else if self.answered {
            State::Speak
        } else {
            State::Think
        }
    }

    /// 规则 2：要回的不全是人说的话，想的时候有人说话不作废。
    pub(crate) fn is_kept(&self) -> bool {
        self.items.iter().any(|item| !item.spoken)
    }

    /// 规则 2：还在想，认出了一句话，该作废：叫了它、说的是要回的那件事（`moot`）；第一句写好了，可还有人在出声，再等，念
    /// 出来就是很久以前的话了。
    pub(crate) fn is_moot(&self, moot: bool, voices: &[Voice]) -> bool {
        let late = !self.lines.is_empty() && voices.iter().any(|voice| voice.ended.is_none());
        self.state() == State::Think && (moot || late)
    }

    /// 规则 5：有人说话不打断，并进去。
    pub(crate) fn is_at_work(&self) -> bool {
        !self.over && (self.working.is_some() || self.foreign)
    }

    pub(crate) fn is_done(&self) -> bool {
        self.over && self.lines.is_empty() && self.reading.is_none() && self.joining.is_empty()
    }

    /// 规则 5：活做到什么时候为止；没在做的、主人要它做的没有。
    pub(crate) fn work_ends(&self) -> Option<u64> {
        let limited = !self.over && !self.items.iter().any(|item| item.owner);
        self.working
            .filter(|_| limited)
            .map(|since| since + WORK_MS)
    }
}
