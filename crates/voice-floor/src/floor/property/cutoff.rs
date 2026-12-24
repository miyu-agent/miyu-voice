//! 性质测试的检查（施工 LV-76）：被打断以后听到了有字的话，旧的那一轮就作废，它的句子一句都不再播；不是对 AI 说的另开一轮，
//! 照规则开、开不了的有说得通的缘故。照规则另记一份，和场控交出的动作逐条对。

use std::collections::{BTreeMap, BTreeSet};

use super::Item;
use super::check::Ledger;
use crate::{Action, Event, Reason, To, What, Why};

/// 判断完的一句：行、结束的时刻、是不是对 AI 说的。
type Line = (String, u64, bool);

/// 该再开的一轮：被打断的是哪一轮、那次人声什么时候开口。
type Next = (u64, u64);

#[derive(Default)]
struct Book {
    heard: Ledger,
    onset: u64,
    lines: Vec<Line>,
    /// 留着的轮，各是哪一次人声打断的（开口的时刻）；最近一次留下的那一次人声。
    parked: BTreeSet<u64>,
    gate: u64,
    /// 有没有留着的轮在等那一次人声的结果；结果到了没有。
    gated: bool,
    known: bool,
    /// 每一轮最近一次留下的时刻、连着第几次。
    parked_at: BTreeMap<u64, u64>,
    times: BTreeMap<u64, u32>,
    /// 听到了有字的话、不能再说的轮；还没出过声的不算。
    dead: BTreeSet<u64>,
    /// 等结果超时、接着说了的轮：那次人声开口、接着说的时刻。
    late: BTreeMap<u64, (u64, u64)>,
    /// 出过声的轮；正在播的那一句。
    sounded: BTreeSet<u64>,
    playing: Option<u64>,
    rounds: BTreeMap<u64, u64>,
    hushed: Option<u64>,
    /// 最近判断完的一句是不是对 AI 说的。
    to_ai: bool,
    /// 刚作废、还没说要不要再开。
    asked: Option<u64>,
    next: Option<Next>,
    /// 再开了几轮；没有字、接着说了几次。
    opened: usize,
    resumed: usize,
    problems: Vec<String>,
}

impl Book {
    /// 打断它的那次人声里有字的话（并进了正在跑的一轮的不算）。
    fn words(&self) -> impl Iterator<Item = &Line> {
        self.lines.iter().filter(|(_, end, _)| *end >= self.gate)
    }

    fn cut(&mut self) {
        self.dead.extend(self.parked.intersection(&self.sounded));
    }

    fn event(&mut self, at: u64, event: &Event) {
        if let Some(round) = self.asked.take() {
            self.problems.push(format!(
                "{at}: round {round} was cut off by words, but nobody decided what comes next"
            ));
        }
        if let Event::Onset { at: onset } = event
            && !self.heard.voice
        {
            self.onset = (*onset).min(at);
        }
        self.heard.event(at, event);
        match event {
            Event::Sentence(sentence) => {
                self.rounds.entry(sentence.id).or_insert(sentence.round);
            }
            Event::Judged(judged) => {
                let ai = judged.to == To::Ai;
                self.to_ai = ai;
                self.lines.push((judged.line.clone(), judged.end, ai));
                if judged.end >= self.gate {
                    self.known = true;
                    self.cut();
                }
                let late = self.late.iter().filter(|(round, (from, to))| {
                    self.sounded.contains(round) && (*from..=*to).contains(&judged.end)
                });
                let late: Vec<u64> = late.map(|(round, _)| *round).collect();
                // 又被打断、留着的：和一起留着的都作废。
                if late.iter().any(|round| self.parked.contains(round)) {
                    self.cut();
                }
                self.dead.extend(late);
                if ai {
                    self.next = None;
                }
            }
            Event::PlayStarted { id } | Event::PlayEnded { id } if self.playing == Some(*id) => {
                self.sounded.extend(self.rounds.get(id));
                self.playing
                    .take_if(|_| matches!(event, Event::PlayEnded { .. }));
            }
            Event::Address { on: true } => self.next = None,
            Event::Hush | Event::Switch { .. } => {
                self.hushed = matches!(event, Event::Hush).then_some(at);
                self.next = None;
                if matches!(event, Event::Switch { .. }) {
                    self.lines.clear();
                }
            }
            _ => self.to_ai = false,
        }
    }

    fn action(&mut self, at: u64, action: &Action) {
        match action {
            Action::Merge { line, .. } => self.lines.retain(|(known, _, _)| known != line),
            Action::Park { round } => {
                self.parked.insert(*round);
            }
            Action::Resume { round } => {
                self.parked.remove(round);
                if !self.known && self.gated {
                    self.late.insert(*round, (self.gate, at));
                }
                self.gated &= !self.parked.is_empty();
                self.resumed += 1;
                if self.dead.contains(round) {
                    self.problems.push(format!(
                        "{at}: round {round} went on although people had said something"
                    ));
                }
            }
            Action::Hold { .. } | Action::Stop => self.playing = None,
            Action::Play { id } => {
                self.playing = Some(*id);
                if self.rounds.get(id).is_some_and(|of| self.dead.contains(of)) {
                    self.problems.push(format!(
                        "{at}: sentence {id} was said again although people had said something"
                    ));
                }
            }
            Action::Start(start) if start.reason == Reason::CutOff => self.start(at, start),
            Action::Log(note) => match (note.what, note.why) {
                // 被人声打断留着的（为后来一句话留着的不算，施工 LV-83）。
                (What::Park(round), Why::Persisted) => {
                    self.parked_at.insert(round, at);
                    self.gate = self.onset;
                    self.gated = true;
                    self.known = false;
                    if self.words().next().is_some() {
                        self.cut();
                    }
                }
                (What::Interrupt(round), why) => {
                    self.parked.remove(&round);
                    self.gated &= !self.parked.is_empty();
                    if why == Why::Heard {
                        if !self.dead.contains(&round) {
                            self.problems
                                .push(format!("{at}: round {round} dropped without words"));
                        }
                        let ai = self.to_ai || self.words().any(|(_, _, ai)| *ai);
                        self.asked = (!ai).then_some(round);
                    }
                }
                (What::Finish(round), _) => {
                    self.parked.remove(&round);
                    self.gated &= !self.parked.is_empty();
                }
                (What::Ignore, Why::Odd(crate::Odd::PlayTimeout)) => {
                    let round = self.playing.take().and_then(|id| self.rounds.get(&id));
                    self.sounded.extend(round);
                }
                // 攒够 800 毫秒时还在播的：开始播漏报了也算出过声。
                (What::Hold(id) | What::LetFinish(id), Why::Persisted) => {
                    self.sounded.extend(self.rounds.get(&id));
                }
                (What::CutOff(round), Why::Heard) => {
                    self.asked = None;
                    let gate = self.late.get(&round).map_or(self.gate, |(from, _)| *from);
                    self.next = Some((round, gate));
                }
                (What::CutOff(round), _) => self.not_opened(at, round),
                _ => {}
            },
            _ => {}
        }
    }

    /// 说了不开：连着两次了，留着满 20 秒了，或者「让它停」以后那 30 秒盖过了这 20 秒。
    fn not_opened(&mut self, at: u64, round: u64) {
        self.asked = None;
        self.next = None;
        let times = self.times.get(&round).copied().unwrap_or(0);
        let late = self.parked_at.get(&round).copied().unwrap_or(0) + 20_000;
        let hushed = self.hushed.is_some_and(|hush| hush + 30_000 >= late);
        if times < 2 && at < late && !hushed {
            self.problems.push(format!(
                "{at}: nothing follows round {round} for no reason (times {times})"
            ));
        }
    }

    fn start(&mut self, at: u64, start: &crate::Start) {
        self.opened += 1;
        let Some((round, gate)) = self.next.take().filter(|next| Some(next.0) == start.cut) else {
            self.problems.push(format!(
                "{at}: round {} follows {:?}, which nobody cut off",
                start.round, start.cut
            ));
            return;
        };
        let times = self.times.get(&round).copied().unwrap_or(0) + 1;
        self.times.insert(start.round, times);
        let settled = !self.heard.voice && self.heard.end.is_none_or(|end| end + 1_500 <= at);
        let hushed = self.hushed.is_some_and(|hush| at < hush + 30_000);
        let late = at >= self.parked_at.get(&round).copied().unwrap_or(0) + 20_000;
        let last = self
            .lines
            .iter()
            .rfind(|(_, end, _)| *end >= gate)
            .map(|(line, _, _)| line);
        let known = |line: &String| self.lines.iter().any(|(known, _, ai)| known == line && !ai);
        if times > 2
            || !settled
            || hushed
            || late
            || last != start.lines.last()
            || !start.lines.iter().all(known)
        {
            self.problems.push(format!(
                "{at}: round {} after {round}: times {times}, settled {settled}, hushed {hushed}, late {late}, answers {:?}, last words {last:?}",
                start.round, start.lines
            ));
        }
    }
}

/// 照记录逐条对；交回违反的地方、被打断以后再开了几轮、没有字接着说了几次。
pub(super) fn check_cutoff(record: &[(u64, Item)]) -> (Vec<String>, usize, usize) {
    let mut book = Book::default();
    for (at, item) in record {
        match item {
            Item::In(event) => book.event(*at, event),
            Item::Out(action) => book.action(*at, action),
        }
    }
    (book.problems, book.opened, book.resumed)
}
