//! 排着的单位（施工 LV-36）：请宿主写的文字（施工 LV-70，`ask.rs`：交来时先等着，场上空了才请、进队）或者宿主建的后续
//! （`Follow`）是一个单位，状态是「还没好」；宿主写出话来报好（`Ready`），撤掉的报撤（`Withdraw`）。两类：付费的（含它们的
//! 后续）一个队，点名和普通的（含它们的后续）一个队，各自照进队的先后。挑哪一个开轮在 `start.rs`：同一类只看队头，队头没好
//! 就等，不越过它。主人的文字（`Written` 的 `Kind::Owner`，施工 LV-70）不用请，交来就进主人的队。

use super::ask::Waiting;
use super::{Floor, POSTS_MAX, clip, note, push_capped};
use crate::sound::syllables;
use crate::{Action, ID_MAX, Kind, Odd, WORDS_MAX, What, Why, Written};

/// 队里的一个单位。
#[derive(Debug, Clone)]
pub(super) struct Unit {
    /// 编号（宿主定；同一时刻在队里的不重）。
    pub(super) id: String,
    /// 种类；付费的带着整理过的、必须说到的词（后续的不留词，所以不查致谢）。
    pub(super) kind: Kind,
    /// 第一次报好的时刻；还没好是 `None`。
    pub(super) ready: Option<u64>,
    /// 请宿主写的是哪几条（施工 LV-70，头一条的编号就是单位的编号）；后续、主人的是空的。
    pub(super) asked: Vec<Waiting>,
}

impl Unit {
    /// 这一轮回的行：请了的那几条，后续、主人的就是它自己。
    pub(super) fn lines(&self) -> Vec<String> {
        if self.asked.is_empty() {
            vec![self.id.clone()]
        } else {
            self.asked.iter().map(|line| line.id.clone()).collect()
        }
    }
}

/// 整理种类带的词：全是标点、表情符号的词永远说不到，不收；后续（`follow`）不查致谢，词都不留。
fn tidy(kind: Kind, follow: bool) -> Kind {
    match kind {
        Kind::Paid { .. } if follow => Kind::Paid { words: Vec::new() },
        Kind::Paid { words } => Kind::Paid {
            words: words
                .iter()
                .map(|word| clip(word, ID_MAX))
                .filter(|word| !syllables(word, crate::POST_SYLLABLES).is_empty())
                .take(WORDS_MAX)
                .collect(),
        },
        other => other,
    }
}

impl Floor {
    /// 来了一条文字：记下时刻，先等着，场上空了再请宿主写（施工 LV-70）；主人的当场建一个单位。
    pub(super) fn written(&mut self, now: u64, written: Written, out: &mut Vec<Action>) {
        self.last_text = Some(now);
        if matches!(written.kind, Kind::Owner) {
            self.follow(&written.id, written.kind, out);
            return;
        }
        let id = clip(&written.id, ID_MAX);
        if self.known(&id) {
            note(out, What::Ignore, Why::Odd(Odd::SameUnit), 0);
            return;
        }
        let line = Waiting {
            id,
            kind: tidy(written.kind, false),
            came: now,
            recalls: 0,
        };
        self.wait_line(line, out);
    }

    /// 宿主建一个后续：建一个单位，不改最近一条文字的时刻；排进它那一类的队尾。编号已经在的只记一笔；队满了丢最早的、
    /// 记一笔。
    pub(super) fn follow(&mut self, id: &str, kind: Kind, out: &mut Vec<Action>) {
        let id = clip(id, ID_MAX);
        if self.known(&id) {
            note(out, What::Ignore, Why::Odd(Odd::SameUnit), 0);
            return;
        }
        let kind = tidy(kind, true);
        let queue = match kind {
            Kind::Paid { .. } => &mut self.pending.paid,
            Kind::Owner => &mut self.pending.owners,
            Kind::Plain | Kind::Named => &mut self.pending.texts,
        };
        let unit = Unit {
            id,
            kind,
            ready: None,
            asked: Vec::new(),
        };
        if push_capped(queue, unit, POSTS_MAX) {
            note(out, What::Ignore, Why::Odd(Odd::TooMany), 0);
        }
    }

    /// 宿主报这个单位好了：记下第一次报的时刻。不在队里的只记一笔。
    pub(super) fn ready_unit(&mut self, now: u64, id: &str, out: &mut Vec<Action>) {
        let id = clip(id, ID_MAX);
        match self.unit_mut(&id) {
            Some(unit) => {
                unit.ready.get_or_insert(now);
            }
            None => note(out, What::Ignore, Why::Odd(Odd::NoUnit), 0),
        }
    }

    /// 宿主撤掉一个还没开轮的单位。不在队里的只记一笔。
    pub(super) fn withdraw(&mut self, id: &str, out: &mut Vec<Action>) {
        let id = clip(id, ID_MAX);
        let count = |pending: &super::start::Pending| {
            pending.paid.len() + pending.texts.len() + pending.owners.len()
        };
        let before = count(&self.pending);
        self.pending.paid.retain(|unit| unit.id != id);
        self.pending.texts.retain(|unit| unit.id != id);
        self.pending.owners.retain(|unit| unit.id != id);
        if count(&self.pending) == before {
            note(out, What::Ignore, Why::Odd(Odd::NoUnit), 0);
        }
    }

    /// 「让它停」：等着请的文字、两类队里排着的单位和欠的补谢都清掉。
    pub(super) fn clear_units(&mut self) {
        self.pending.waiting.clear();
        self.pending.paid.clear();
        self.pending.texts.clear();
        self.pending.owners.clear();
        self.pending.owed.clear();
    }

    /// 这个编号已经在了：等着请的，或者队里的单位（含它回的几条）。
    fn known(&self, id: &str) -> bool {
        let pending = &self.pending;
        pending.waiting.iter().any(|line| line.id == id)
            || pending
                .paid
                .iter()
                .chain(&pending.texts)
                .chain(&pending.owners)
                .any(|unit| unit.id == id || unit.asked.iter().any(|line| line.id == id))
    }

    fn unit_mut(&mut self, id: &str) -> Option<&mut Unit> {
        self.pending
            .paid
            .iter_mut()
            .chain(self.pending.texts.iter_mut())
            .chain(self.pending.owners.iter_mut())
            .find(|unit| unit.id == id)
    }
}

#[cfg(test)]
mod tests;
