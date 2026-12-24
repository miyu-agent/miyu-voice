//! 性质测试的检查（施工 LV-83）：一轮还没出声，人又说了一句。以前写的扣着、不要了的不播；重来的行带全；对 AI 说的话一句不丢。

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::Item;
use crate::{Action, Event, Odd, Reason, To, Took, What, Why};

/// 后端没说怎么接的，扣着的最多扣多久（[`crate::FloorConfig::merge_lost`]）。
const LOST: u64 = 5_000;

#[derive(Default)]
struct Check {
    /// 每一句是哪一轮的；每一轮的原因、回的行。
    rounds: BTreeMap<u64, u64>,
    lines: BTreeMap<u64, (Reason, BTreeSet<String>)>,
    /// 出过声的轮、正在播的一句、不要了的句子。
    sounded: BTreeSet<u64>,
    playing: Option<u64>,
    gone: BTreeSet<u64>,
    /// 扣着的轮：从什么时候起、后端说并进去了没有。
    waits: BTreeMap<u64, (u64, bool)>,
    /// 问了后端、还没说怎么接的几句。
    asked: BTreeMap<u64, VecDeque<String>>,
    /// 对 AI 说的、还没有一轮回它的几句。
    owed: BTreeMap<String, u64>,
    /// 重来的那一轮要带的行。
    again: Option<BTreeSet<String>>,
    problems: Vec<String>,
    /// 扣过几次、重来过几次。
    counts: (usize, usize),
}

impl Check {
    /// 后端一直没有说怎么接的：扣到了头，都算排在后面。
    fn lost(&mut self, at: u64) {
        let asked = &mut self.asked;
        self.waits.retain(|round, (since, joined)| {
            let lost = !*joined && at >= *since + LOST;
            if lost {
                asked.remove(round);
            }
            !lost
        });
    }

    fn event(&mut self, at: u64, event: &Event) {
        match event {
            Event::Judged(judged) if judged.to == To::Ai => {
                self.owed.insert(judged.line.clone(), at);
            }
            Event::Sentence(sentence) => {
                self.rounds.entry(sentence.id).or_insert(sentence.round);
            }
            Event::PlayStarted { id } if self.playing == Some(*id) => {
                self.sounded.extend(self.rounds.get(id));
            }
            Event::PlayEnded { id } if self.playing == Some(*id) => {
                self.sounded.extend(self.rounds.get(id));
                self.playing = None;
            }
            Event::PlayStopped { id, .. } if self.playing == Some(*id) => self.playing = None,
            Event::Took { round, how } => self.took(*round, *how),
            Event::Revise { round, keep } => {
                if self.waits.remove(round).is_some() && !keep {
                    self.forget(*round);
                }
            }
            Event::Switch { .. } => {
                self.owed.clear();
                self.asked.clear();
                self.waits.clear();
            }
            _ => {}
        }
    }

    fn took(&mut self, round: u64, how: Took) {
        let Some(line) = self.asked.get_mut(&round).and_then(VecDeque::pop_front) else {
            return;
        };
        let more = self
            .asked
            .get(&round)
            .is_some_and(|lines| !lines.is_empty());
        let held = self.waits.contains_key(&round);
        match how {
            Took::In => {
                self.owed.remove(&line);
                if let Some((_, joined)) = self.waits.get_mut(&round) {
                    *joined = !more;
                }
            }
            Took::Restart if held => {
                self.counts.1 += 1;
                self.waits.remove(&round);
                self.forget(round);
                let (reason, lines) = &self.lines[&round];
                let mut again = lines.clone();
                if *reason == Reason::Owner {
                    again = self
                        .asked
                        .remove(&round)
                        .unwrap_or_default()
                        .into_iter()
                        .collect();
                    again.insert(line);
                }
                self.asked.remove(&round);
                self.again = Some(again);
            }
            Took::Restart | Took::Later => {
                if !more {
                    self.waits.remove(&round);
                }
            }
        }
    }

    /// 这一轮到现在为止交来的都不能再播。
    fn forget(&mut self, round: u64) {
        let old = self.rounds.iter().filter(|(_, of)| **of == round);
        self.gone.extend(old.map(|(id, _)| *id));
    }

    fn action(&mut self, at: u64, action: &Action) {
        match action {
            Action::Merge { round, line, quiet } => {
                let playing = self.playing.and_then(|id| self.rounds.get(&id)) == Some(round);
                let voiced = matches!(
                    self.lines[round].0,
                    Reason::Addressed | Reason::CutOff | Reason::Unsure | Reason::Owner
                );
                if *quiet != (voiced && !self.sounded.contains(round) && !playing) {
                    self.problems.push(format!(
                        "{at}: round {round} quiet is {quiet}, which is wrong"
                    ));
                }
                if *quiet {
                    self.counts.0 += 1;
                    self.waits.insert(*round, (at, false));
                }
                self.asked
                    .entry(*round)
                    .or_default()
                    .push_back(line.clone());
                if let Some((_, lines)) = self.lines.get_mut(round) {
                    lines.insert(line.clone());
                }
            }
            Action::Start(start) => {
                let lines: BTreeSet<String> = start.lines.iter().cloned().collect();
                for line in &lines {
                    self.owed.remove(line);
                }
                if let Some(again) = self.again.take()
                    && !(start.reason == Reason::Addressed && again.is_subset(&lines))
                {
                    self.problems.push(format!(
                        "{at}: started over with {:?} {lines:?} instead of {again:?}",
                        start.reason
                    ));
                }
                self.lines.insert(start.round, (start.reason, lines));
            }
            Action::Play { id } => {
                if self.gone.contains(id) {
                    self.problems
                        .push(format!("{at}: said {id}, which was not wanted any more"));
                }
                let round = self.rounds.get(id).copied().unwrap_or_default();
                if self.waits.contains_key(&round) {
                    self.problems
                        .push(format!("{at}: said {id} while it was held back"));
                }
                self.playing = Some(*id);
            }
            Action::Stop | Action::Hold { .. } => self.playing = None,
            Action::Interrupt { round, .. } => {
                // 被打断、让它停：问了还没说怎么接的跟着不管了。
                for line in self.asked.remove(round).unwrap_or_default() {
                    self.owed.remove(&line);
                }
                self.waits.remove(round);
            }
            Action::Log(note) => match (note.what, note.why) {
                (What::Ignore, Why::Odd(Odd::PlayTimeout)) => {
                    let round = self.playing.take().and_then(|id| self.rounds.get(&id));
                    self.sounded.extend(round);
                }
                (What::Hold(id) | What::LetFinish(id), Why::Persisted) => {
                    self.sounded.extend(self.rounds.get(&id));
                }
                // 那一轮收尾了，还没说怎么接的都算排在后面。
                (What::Finish(round), _) => {
                    self.asked.remove(&round);
                }
                // 等着的太多，丢了最早的。
                (What::Ignore, Why::Odd(Odd::TooMany)) => self.owed.clear(),
                _ => {}
            },
            _ => {}
        }
    }
}

/// 照记录逐条对；交回违反的地方，扣过、重来过几次。
pub(super) fn check_revised(record: &[(u64, Item)]) -> (Vec<String>, (usize, usize)) {
    let mut check = Check::default();
    for (at, item) in record {
        check.lost(*at);
        match item {
            Item::In(event) => check.event(*at, event),
            Item::Out(action) => check.action(*at, action),
        }
    }
    for (line, at) in check.owed {
        check
            .problems
            .push(format!("{at}: nobody ever answered {line}"));
    }
    (check.problems, check.counts)
}
