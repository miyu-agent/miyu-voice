//! 手上的东西：内容、人声、念的一句、一轮。四个状态没有另外记，由手上有没有一轮、那一轮到了哪一步算出来。

use std::collections::VecDeque;

use crate::{AGAIN_MAX, NEARLY_MS, WORK_MS};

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

/// 开始想以前等多久（规则 1，[`crate::Patience`]）。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Wait {
    /// 不等：叫了它的、外面开的。
    #[default]
    No,
    /// 照 `chat_ms`。
    Chat,
    /// 照 `talk_ms`。
    Talk,
}

/// 一条是哪里来的；付费的看 [`Item::paid`]。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum From {
    /// 开了外面那一轮的。
    #[default]
    Outside,
    /// 听到的一句话。
    Voice,
    /// 弹幕、付费的。
    Chat,
}

/// 一条还没有结局的内容。
#[derive(Debug, Default)]
pub(crate) struct Item {
    pub(crate) id: u64,
    /// 是主人说的。
    pub(crate) owner: bool,
    pub(crate) from: From,
    pub(crate) quiet: Quiet,
    pub(crate) wait: Wait,
    /// 付费的，和要念到的名字。
    pub(crate) paid: Option<Vec<String>>,
    /// 没算回过，又来了几次。
    pub(crate) again: u8,
    /// 规则 2：写好了没念，连同想的时候听到的话重新想过几次。和 `again` 分开数，用完了就照念，不会丢。
    pub(crate) anew: u8,
    /// 上一次回它的话一整句都没有人听到：被打断了，或者写好了没念就重新想（规则 2、7）。
    pub(crate) unheard: bool,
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

/// 手上的一轮说了没有。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Told {
    /// 还没有；到结束都没有的，是它选择不说。
    #[default]
    No,
    /// 念过、出过错、被打断，要回的算回过了。
    Yes,
    /// 有写好的作废过：一整句都没念完的，规则 7 另算。
    Cut,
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
    pub(crate) told: Told,
    /// 有写好的作废了，之后还没有新的话并进来：它不知道那几句没念。
    pub(crate) unaware: bool,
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
        } else if self.told != Told::No {
            State::Speak
        } else {
            State::Think
        }
    }

    pub(crate) fn tells(&mut self, told: Told) {
        self.told = self.told.max(told);
        self.unaware |= told == Told::Cut;
    }

    /// 还没开口就不要这一轮了：要回的仍然算新的；写好过的，弹幕、付费的记下回答没有人听到。
    pub(crate) fn unsaid(self) -> Vec<Item> {
        let written = !self.lines.is_empty();
        let mut items = self.items;
        for item in items.iter_mut().filter(|item| item.from == From::Chat) {
            item.unheard |= written;
        }
        items
    }

    /// 规则 2：要回的不全是人说的话，想的时候有人说话不作废。
    pub(crate) fn is_kept(&self) -> bool {
        self.items.iter().any(|item| item.from != From::Voice)
    }

    /// 规则 2：还在想，认出了一句话，该作废：叫了它、说的是要回的那件事（`moot`）；第一句写好了，可还有人在出声，再等，念
    /// 出来就是很久以前的话了。
    pub(crate) fn is_moot(&self, moot: bool, voices: &[Voice]) -> bool {
        let late = !self.lines.is_empty() && voices.iter().any(|voice| voice.ended.is_none());
        self.state() == State::Think && (moot || late)
    }

    /// 规则 2：第一句要开口了，可是有人在它想的时候说过话（`fresh` 里），它写的时候没听到：回弹幕、付费的不念，重新想。次数用完了的
    /// 照念。
    pub(crate) fn is_behind(&self, fresh: &[Item]) -> bool {
        let mut chats = self.items.iter().filter(|item| item.from == From::Chat);
        self.state() == State::Think
            && !self.lines.is_empty()
            && fresh.iter().any(|item| item.from == From::Voice)
            && chats.clone().next().is_some()
            && chats.all(|item| item.anew < AGAIN_MAX)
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
