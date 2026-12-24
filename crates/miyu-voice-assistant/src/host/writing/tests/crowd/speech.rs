//! 「挤着来」里主播对 AI 说的话（施工 LV-83）：每一句最后念的那次回答都是听过它写的，或者是调工具的退路；没有一句悄悄没人回。
//!
//! 主播说的每一行记进会话时占一个序号；假的核心写的每一句记着写它的时候看到了第几号为止、是哪一件活写的。

use std::collections::{BTreeMap, BTreeSet};

use voice_floor::Reason;

use super::fakes::Order;
use super::world::World;
use crate::host::writing::Do;

#[derive(Default)]
pub(super) struct Speech {
    /// 每一行在会话里的序号。
    lines: BTreeMap<String, u64>,
    /// 最近一句对 AI 说的。
    newest: u64,
    /// 每一轮为什么开、回的行。
    rounds: BTreeMap<u64, (Reason, Vec<String>)>,
    /// 出过声的轮，出声以前最近的那一句。
    sounded: BTreeMap<u64, u64>,
    /// 去写过的场控的轮；人又说了一句、该重来的轮。
    asked: BTreeSet<u64>,
    dead: BTreeSet<u64>,
    /// 对 AI 说的每一句最近交给了哪一轮；被打断、收住、写不成的轮。
    given: BTreeMap<u64, u64>,
    gone: BTreeSet<u64>,
    /// 重来了几次；念了听过最后一句的、念了退路的，各几轮。
    pub(super) again: usize,
    pub(super) fresh: BTreeSet<u64>,
    pub(super) old: BTreeSet<u64>,
}

/// 人说话开的一轮。
fn voiced(reason: Reason) -> bool {
    matches!(reason, Reason::Addressed | Reason::CutOff | Reason::Unsure)
}

impl Speech {
    /// 这几行的序号。
    pub(super) fn seqs(&self, lines: &[String]) -> Vec<u64> {
        lines
            .iter()
            .filter_map(|line| self.lines.get(line).copied())
            .collect()
    }

    /// 这一轮写的话是不是回人说的话的：人说话开的，或者那样的一件调完工具接着说的（`R<轮>+<n>`）。
    fn replies(&self, round: u64) -> bool {
        let Some((reason, lines)) = self.rounds.get(&round) else {
            return false;
        };
        if *reason != Reason::Owner {
            return voiced(*reason);
        }
        lines
            .first()
            .and_then(|unit| unit.strip_prefix('R')?.split('+').next()?.parse().ok())
            .and_then(|of: u64| self.rounds.get(&of))
            .is_some_and(|(reason, _)| voiced(*reason))
    }

    /// 「让它停」：还没去写的不写了。
    pub(super) fn hushed(&mut self) {
        self.given.clear();
    }

    /// 换场景：以前的都不算了。
    pub(super) fn switched(&mut self) {
        self.given.clear();
        self.newest = 0;
    }
}

impl World {
    /// 引擎交出来的一件事，先记账。交回要不要再交给调核心的那一头。
    pub(super) fn speech_order(&mut self, order: &Order) -> bool {
        let speech = &mut self.speech;
        match order {
            Order::Record(line) => {
                speech.lines.insert(line.clone(), self.core.next());
                return false;
            }
            Order::Start(start) => {
                let lines = (start.reason, start.lines.clone());
                speech.rounds.insert(start.round, lines);
                if start.reason == Reason::Addressed {
                    speech.again += usize::from(start.lines.len() > 1);
                    for seq in speech.seqs(&start.lines) {
                        speech.newest = speech.newest.max(seq);
                        speech.given.insert(seq, start.round);
                    }
                }
            }
            Order::Merge { round, lines, .. } => {
                for seq in speech.seqs(lines) {
                    speech.newest = speech.newest.max(seq);
                    speech.given.insert(seq, *round);
                }
            }
            // 「让它停」：还没去写的也不写了。
            Order::Hushed => speech.hushed(),
            Order::Interrupt(round, _) | Order::Cancel(round) => {
                speech.gone.insert(*round);
            }
            _ => {}
        }
        true
    }

    /// 问在写的回答怎么接以前：还没出声、去写了、没有在调工具的一轮该重来，以前写的一句都不能再出声。
    pub(super) fn speech_merge(&mut self, round: u64, quiet: bool) {
        let working = self
            .core
            .running
            .as_ref()
            .is_some_and(|turn| turn.request.round == Some(round) && turn.working());
        let voiced = self
            .speech
            .rounds
            .get(&round)
            .is_some_and(|(reason, _)| voiced(*reason));
        if quiet && voiced && self.speech.asked.contains(&round) && !working {
            self.speech.dead.insert(round);
        }
    }

    /// 在写的回答交出来的一件事。
    pub(super) fn speech_do(&mut self, todo: &Do) {
        if let Do::Respond {
            round: Some(round),
            join: false,
            ..
        } = todo
        {
            self.speech.asked.insert(*round);
        }
    }

    /// 一句开始念了。
    pub(super) fn speech_said(&mut self, round: u64, text: &str) {
        if !self.speech.replies(round) {
            return;
        }
        let newest = self.speech.newest;
        let need = *self.speech.sounded.entry(round).or_insert(newest);
        let tag: u64 = text.trim_end_matches(['说', '。']).parse().unwrap_or(0);
        let Some((job, seen)) = self.core.written.get(&tag).copied() else {
            return;
        };
        if self.speech.dead.contains(&round) {
            self.found.push(format!(
                "{}: round {round} said {text}, but it should have started over",
                self.now
            ));
        }
        if seen >= need {
            self.speech.fresh.insert(round);
            return;
        }
        // 退路：那一句并进去以后，那一件没有再写出听过它的。
        let after = self.core.joined_at.get(&need).copied().unwrap_or(need);
        let newer = self
            .core
            .written
            .values()
            .any(|(of, seen)| *of == job && *seen >= after);
        if newer {
            self.found.push(format!(
                "{}: round {round} said {text}, written before line {need}, although job {job} had answered it",
                self.now
            ));
        }
        self.speech.old.insert(round);
    }

    /// 跑完以后：对 AI 说的每一句，要么核心收下过，要么它那一轮被打断、收住、写不成。
    pub(super) fn speech_problems(&self) -> Vec<String> {
        let speech = &self.speech;
        speech
            .given
            .iter()
            .filter(|(seq, round)| {
                !self.core.answered.contains(seq) && !speech.gone.contains(round)
            })
            .map(|(seq, round)| format!("line {seq} of round {round} was never answered"))
            .collect()
    }

    /// 核心一直不收的一轮：那几句没有人回，不算丢。
    pub(super) fn speech_refused(&mut self, round: Option<u64>) {
        self.speech.gone.extend(round);
    }
}
