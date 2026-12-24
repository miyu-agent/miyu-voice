//! 交来了、还没请写的文字（施工 LV-70）。请不请、什么时候请、什么时候不回了都由场控定（`voice-floor` 的 `ask.rs`），这里只记着
//! 有哪几条，照场控说的做；场控认得的以这里为准：请来的里面这里没有的（已经收了尾、推过 `dropped`）不写，一条都没有的撤掉。

use std::collections::BTreeSet;

use super::job::{Job, Write};
use super::{Class, Do, Fact, Text, Why, Writing};

impl Text {
    /// 它在场控、引擎那边的行号，也是它自己那个单位的编号。
    #[must_use]
    pub fn unit(&self) -> String {
        format!("T{}", self.seq)
    }
}

/// 记着多少条收回以前写过的。
const USED_MAX: usize = 64;

/// 等着请写的文字。
#[derive(Debug, Clone, Default)]
pub(super) struct Waits {
    /// 照交来的先后；连同交来（或者收回来）的时刻。
    list: Vec<(u64, Text)>,
    /// 收回、重来以前开过一轮的几条的序号：核心里已经当过触发了，再写的时候不能放进 `to`。
    used: BTreeSet<u64>,
}

impl Waits {
    pub(super) fn push(&mut self, now: u64, text: Text) {
        self.list.push((now, text));
    }

    /// 核心已经照它开过一轮、并进去过了。
    pub(super) fn mark_used(&mut self, seq: u64) {
        self.used.insert(seq);
        while self.used.len() > USED_MAX {
            self.used.pop_first();
        }
    }

    /// 核心没有收下：不算当过触发。
    pub(super) fn unmark(&mut self, seqs: &[u64]) {
        self.used.retain(|seq| !seqs.contains(seq));
    }

    /// 收回来的一条；`used` 是核心已经照它开过一轮。
    fn give_back(&mut self, now: u64, text: Text, used: bool) {
        if used {
            self.mark_used(text.seq);
        }
        self.list.push((now, text));
        self.list.sort_by_key(|(_, text)| text.seq);
    }

    /// 核心已经照它开过一轮了没有。
    pub(super) fn used(&self, seq: u64) -> bool {
        self.used.contains(&seq)
    }

    /// 拿出 `ids` 里认得的，照 `ids` 的先后。
    fn take(&mut self, ids: &[String]) -> Vec<Text> {
        ids.iter()
            .filter_map(|id| {
                let index = self.list.iter().position(|(_, text)| text.unit() == *id)?;
                Some(self.list.remove(index).1)
            })
            .collect()
    }

    /// 付费的、点名的有几条（算进 `busy` 的数）。
    pub(super) fn named_or_paid(&self) -> usize {
        self.list
            .iter()
            .filter(|(_, text)| text.class != Class::Plain)
            .count()
    }

    /// 场控说这几条不回了。
    pub(super) fn late(&mut self, ids: &[String], out: &mut Vec<Do>) {
        for text in self.take(ids) {
            out.push(Do::Dropped {
                seq: text.seq,
                why: Why::Late,
            });
        }
    }

    /// 普通的等了 `limit` 毫秒场控都没有说话：不回了（事情在路上丢了，见 [`super::Limits::lost_ms`]）。
    pub(super) fn lost(&mut self, now: u64, limit: u64, out: &mut Vec<Do>) {
        self.list.retain(|(since, text)| {
            let lost = text.class == Class::Plain && now.saturating_sub(*since) >= limit;
            if lost {
                out.push(Do::Dropped {
                    seq: text.seq,
                    why: Why::Late,
                });
            }
            !lost
        });
    }

    /// 「让它停」、换场景：全部不回了。
    pub(super) fn clear(&mut self, why: Why, out: &mut Vec<Do>) {
        for (_, text) in std::mem::take(&mut self.list) {
            out.push(Do::Dropped { seq: text.seq, why });
        }
    }

    /// 换了会话：以前当过触发的都不在这里面了。
    pub(super) fn forget_used(&mut self) {
        self.used.clear();
    }
}

impl Writing {
    /// 场控请写这几条：合成一件活去分派。认得的一条都没有：告诉场控撤掉这个单位，不然它一直等。
    pub(super) fn invite(&mut self, now: u64, ids: &[String], out: &mut Vec<Do>) {
        let Some(unit) = ids.first() else {
            return;
        };
        let texts = self.waits.take(ids);
        if texts.is_empty() {
            out.push(Do::Withdraw { id: unit.clone() });
            return;
        }
        let id = self.take_id();
        self.add(Job::invited(id, now, unit, texts));
    }

    /// 场控收回请了的一个单位：在写的打断它自己那一轮，写好没播的扔掉（在主线上写的记「没说出来」），这几条回来等下一次请。
    pub(super) fn recall(&mut self, now: u64, unit: &str, out: &mut Vec<Do>) {
        let main = self.main.clone();
        let Some(job) = self.jobs.iter_mut().find(|job| job.is_unit(unit)) else {
            return;
        };
        if matches!(job.write, Write::Running | Write::Responding)
            && let Some(session) = job.session(main.as_deref())
        {
            out.push(Do::Interrupt { session });
        }
        let unsaid = job.unsaid();
        if job.on_main() && !unsaid.is_empty() {
            self.facts.push_back(Fact::Unsaid(unsaid));
        }
        // 开过轮的（在跑、跑完了）核心都记成当过触发；还在等主线、等画面的没有。
        let used = !matches!(job.write, Write::Waiting | Write::Looking);
        for text in job.take_back(out) {
            self.waits.give_back(now, text, used);
        }
    }
}
