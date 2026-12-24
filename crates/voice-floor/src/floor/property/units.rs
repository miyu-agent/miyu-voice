//! 性质测试的检查：等着的文字、请宿主写、收回、不回了（施工 LV-70），和两类队（施工 LV-36）。照规则另记一份，和场控交出的动作
//! 逐条对。

use std::collections::{BTreeSet, VecDeque};

use super::Item;
use super::check::Ledger;
use crate::{Action, Event, Kind, POSTS_MAX, Reason, What, Why};

/// 等着的一条。
#[derive(Debug, Clone)]
struct Line {
    id: String,
    kind: Kind,
    came: u64,
    recalls: u32,
}

/// 队里的一个单位：编号、报过好没有、请了的那几条（后续、主人的是空的）、请了以后一次人声攒到过多少。
#[derive(Debug, Clone, Default)]
struct Unit {
    id: String,
    ready: bool,
    asked: Vec<Line>,
    heard: u64,
}

impl Unit {
    fn lines(&self) -> Vec<String> {
        if self.asked.is_empty() {
            return vec![self.id.clone()];
        }
        self.asked.iter().map(|line| line.id.clone()).collect()
    }
}

/// 照规则另记的一份。
#[derive(Default)]
pub(super) struct Queues {
    waiting: Vec<Line>,
    paid: VecDeque<Unit>,
    texts: VecDeque<Unit>,
    owners: VecDeque<Unit>,
    /// 正在跑的一轮：编号、它的单位、出过声没有。
    round: Option<(u64, Unit, bool)>,
    parked: BTreeSet<u64>,
    /// 留着的里面，调工具的时候挪到一边的（施工 LV-83）：不挡着请文字。
    aside: BTreeSet<u64>,
    /// 被打断以后要再开一轮（施工 LV-76）。
    cutoff: bool,
    playing: bool,
    plain_after: u64,
    /// 判断到了的话里结束得最晚的时刻。
    judged_to: u64,
    /// 最近一次开轮、说完、对 AI 说话、「让它停」、换会话的时刻：过了 30 秒，普通的几个条件一定都到了（换会话给的 `plain_after`
    /// 更长的除外，那时这个数往后推）。
    calm_since: Option<u64>,
    /// 开了轮的单位、撤掉的单位有几个。
    pub(super) started: usize,
    pub(super) withdrawn: usize,
    /// 请了几次、其中几条合在一起的几次、收回了几次、不回了的几条。
    pub(super) invited: usize,
    pub(super) together: usize,
    pub(super) recalled: usize,
    pub(super) late: usize,
}

fn plain(line: &Line) -> bool {
    line.kind == Kind::Plain
}

fn paid(line: &Line) -> bool {
    matches!(line.kind, Kind::Paid { .. })
}

impl Queues {
    /// 等着的、两类队、主人的队各有几个。
    pub(super) fn lengths(&self) -> [usize; 4] {
        [
            self.waiting.len(),
            self.paid.len(),
            self.texts.len(),
            self.owners.len(),
        ]
    }

    fn units(&mut self) -> impl Iterator<Item = &mut Unit> {
        self.paid
            .iter_mut()
            .chain(&mut self.texts)
            .chain(&mut self.owners)
    }

    /// 有请了还没说的（后续不算）。
    fn asked(&self) -> bool {
        self.paid
            .iter()
            .chain(&self.texts)
            .any(|unit| !unit.asked.is_empty())
    }

    fn known(&mut self, id: &str) -> bool {
        self.waiting.iter().any(|line| line.id == id)
            || self
                .units()
                .any(|unit| unit.id == id || unit.asked.iter().any(|line| line.id == id))
    }

    fn follow(&mut self, id: &str, kind: &Kind) {
        if self.known(id) {
            return;
        }
        let queue = match kind {
            Kind::Paid { .. } => &mut self.paid,
            Kind::Owner => &mut self.owners,
            Kind::Plain | Kind::Named => &mut self.texts,
        };
        while queue.len() >= POSTS_MAX {
            queue.pop_front();
        }
        queue.push_back(Unit {
            id: id.to_string(),
            ..Unit::default()
        });
    }

    fn event(&mut self, at: u64, event: &Event) {
        match event {
            Event::Written(written) if written.kind == Kind::Owner => {
                self.follow(&written.id, &written.kind);
            }
            Event::Written(written) if !self.known(&written.id) => self.waiting.push(Line {
                id: written.id.clone(),
                kind: written.kind.clone(),
                came: at,
                recalls: 0,
            }),
            Event::Follow { id, kind } => self.follow(id, kind),
            Event::Ready { id } => {
                for unit in self.units().filter(|unit| unit.id == *id) {
                    unit.ready = true;
                }
            }
            Event::Withdraw { id } => {
                let before = self.paid.len() + self.texts.len() + self.owners.len();
                for queue in [&mut self.paid, &mut self.texts, &mut self.owners] {
                    queue.retain(|unit| unit.id != *id);
                }
                self.withdrawn += before - (self.paid.len() + self.texts.len() + self.owners.len());
            }
            Event::Address { on: true } => self.cutoff = false,
            Event::Revise { round, .. } => {
                self.aside.remove(round);
            }
            Event::Hush | Event::Switch { .. } => {
                self.cutoff = false;
                if let Event::Switch { plain_after, .. } = event {
                    self.plain_after = plain_after.unwrap_or(0);
                }
                self.calm_since = Some(at);
                self.waiting.clear();
                self.paid.clear();
                self.texts.clear();
                self.owners.clear();
            }
            Event::Judged(judged) => {
                self.judged_to = self.judged_to.max(judged.end);
                self.cutoff &= judged.to != crate::To::Ai;
                self.calm_since = Some(at);
            }
            _ => {}
        }
    }

    /// 请宿主写：场上空了、该请的就是这几条。
    fn invite(&mut self, at: u64, ids: &[String], heard: &Ledger) -> Vec<String> {
        let mut problems = Vec::new();
        if self.round.is_some()
            || self.playing
            || self.parked.iter().any(|round| !self.aside.contains(round))
            || self.cutoff
            || !self.owners.is_empty()
            || self.asked()
        {
            problems.push(format!(
                "{at}: invited {ids:?} while the stage was not empty"
            ));
        }
        let first = |test: &dyn Fn(&Line) -> bool| self.waiting.iter().find(|line| test(line));
        let named = first(&|line| line.kind == Kind::Named);
        let expected: Vec<String> = if let Some(line) = first(&paid) {
            vec![line.id.clone()]
        } else {
            let due: Vec<&Line> = self
                .waiting
                .iter()
                .filter(|line| plain(line) && line.came + 4_000 <= at)
                .collect();
            let settled = !heard.voice && heard.end.is_none_or(|end| end + 1_500 <= at);
            let is_plain = due.first().is_some_and(|line| line.id == ids[0]);
            let known = heard
                .end
                .is_none_or(|end| self.judged_to >= end || end + 3_000 <= at);
            if is_plain && !known {
                problems.push(format!(
                    "{at}: invited {ids:?} before the last words were recognized"
                ));
            }
            if is_plain && !settled {
                problems.push(format!(
                    "{at}: invited {ids:?} before the voice had settled"
                ));
            }
            if is_plain && named.is_some_and(|line| line.came < due[0].came) {
                problems.push(format!(
                    "{at}: invited {ids:?} before an earlier named text"
                ));
            }
            if is_plain {
                due.iter().map(|line| line.id.clone()).collect()
            } else {
                named.iter().map(|line| line.id.clone()).collect()
            }
        };
        if ids != expected {
            problems.push(format!("{at}: invited {ids:?}, expected {expected:?}"));
        }
        let (asked, rest): (Vec<Line>, Vec<Line>) = std::mem::take(&mut self.waiting)
            .into_iter()
            .partition(|line| ids.contains(&line.id));
        self.waiting = rest;
        self.invited += 1;
        self.together += usize::from(asked.len() > 1);
        let queue = if asked.first().is_some_and(paid) {
            &mut self.paid
        } else {
            &mut self.texts
        };
        queue.push_back(Unit {
            id: ids[0].clone(),
            ready: false,
            asked,
            heard: 0,
        });
        problems
    }

    fn recall(&mut self, at: u64, id: &str, round: Option<u64>, heard: &Ledger) -> Vec<String> {
        let mut problems = Vec::new();
        if heard.so_far(at).is_none_or(|so_far| so_far < 800) {
            problems.push(format!("{at}: recalled {id} without 800 ms of voice"));
        }
        let unit = match round {
            Some(round) => self
                .round
                .as_ref()
                .filter(|(of, unit, played)| *of == round && unit.id == id && !played)
                .map(|(_, unit, _)| unit.clone()),
            None => self
                .texts
                .iter()
                .position(|unit| unit.id == id)
                .and_then(|index| self.texts.remove(index)),
        };
        let Some(unit) = unit.filter(|unit| unit.asked.first().is_some_and(plain)) else {
            problems.push(format!(
                "{at}: recalled {id} ({round:?}), which was not asked for"
            ));
            return problems;
        };
        self.recalled += 1;
        self.waiting.extend(unit.asked.into_iter().map(|line| Line {
            recalls: line.recalls + 1,
            ..line
        }));
        self.waiting.sort_by_key(|line| line.came);
        problems
    }

    fn dropped(&mut self, at: u64, ids: &[String]) -> Vec<String> {
        let mut problems = Vec::new();
        for id in ids {
            let Some(index) = self.waiting.iter().position(|line| line.id == *id) else {
                problems.push(format!("{at}: gave up on {id}, which was not waiting"));
                continue;
            };
            let line = self.waiting.remove(index);
            let more = self
                .waiting
                .iter()
                .filter(|other| {
                    std::mem::discriminant(&other.kind) == std::mem::discriminant(&line.kind)
                })
                .count();
            let too_many = more >= if plain(&line) { 6 } else { POSTS_MAX };
            let too_late = plain(&line) && (line.recalls >= 3 || line.came + 60_000 <= at);
            if !too_many && !too_late {
                problems.push(format!("{at}: gave up on {line:?} for no reason"));
            }
            self.late += 1;
        }
        problems
    }

    /// 有文字现在就该请（场上空着，这一刻要开的不算）。
    fn due(&self, at: u64, heard: &Ledger) -> bool {
        let quiet = heard
            .end
            .is_none_or(|end| end + 1_500 <= at && (self.judged_to >= end || end + 3_000 <= at));
        let empty =
            self.parked.is_empty() && !self.cutoff && self.owners.is_empty() && !self.asked();
        // 普通的还要看聊得正热、离 AI 说完多久、「让它停」：这里只认一定到了时候的（都过了 60 秒的已经不等了，取不热、早说
        // 完的）。
        let settled = self
            .calm_since
            .is_none_or(|since| since + 30_000 + self.plain_after <= at);
        empty
            && !heard.voice
            && quiet
            && settled
            && self
                .waiting
                .iter()
                .any(|line| plain(line) && line.came + 4_000 <= at)
    }

    fn start(&mut self, at: u64, start: &crate::Start, ledger: &Ledger) -> Vec<String> {
        let mut problems = Vec::new();
        let asked = self.asked();
        let queue = match start.reason {
            Reason::Paid => &mut self.paid,
            Reason::Named | Reason::Plain => &mut self.texts,
            Reason::Owner => &mut self.owners,
            reason => {
                let own = matches!(reason, Reason::Unsure | Reason::Silence);
                if own && self.cutoff {
                    problems.push(format!("{at}: {reason:?} round before the cut-off one"));
                }
                self.cutoff &= reason != Reason::CutOff;
                if own && (asked || self.due(at, ledger)) {
                    problems.push(format!("{at}: {reason:?} round before a text"));
                }
                self.round = Some((start.round, Unit::default(), false));
                return problems;
            }
        };
        // 请了的先说，没有请了的是队头。
        let index = queue
            .iter()
            .position(|unit| !unit.asked.is_empty())
            .unwrap_or(0);
        let unit = queue.remove(index).unwrap_or_default();
        if !unit.ready || unit.lines() != start.lines {
            problems.push(format!(
                "{at}: round {} ({:?}) answers {:?}, but the head of its line was {unit:?}",
                start.round, start.reason, start.lines
            ));
        }
        if asked && unit.asked.is_empty() && start.reason != Reason::Owner {
            problems.push(format!(
                "{at}: {:?} went before an invited text",
                start.lines
            ));
        }
        self.started += 1;
        self.round = Some((start.round, unit, false));
        problems
    }

    fn action(&mut self, at: u64, action: &Action, heard: &Ledger) -> Vec<String> {
        match action {
            Action::Invite { ids } => return self.invite(at, ids, heard),
            Action::Recall { id, round } => return self.recall(at, id, *round, heard),
            Action::Late { ids } => return self.dropped(at, ids),
            Action::Start(start) => {
                self.calm_since = Some(at);
                return self.start(at, start, heard);
            }
            Action::Play { id } => {
                self.playing = true;
                if let Some((round, unit, played)) = &self.round
                    && !played
                    && unit.asked.first().is_some_and(plain)
                    && unit.heard >= 800
                {
                    return vec![format!(
                        "{at}: round {round} played {id} after {} ms of voice",
                        unit.heard
                    )];
                }
            }
            Action::Stop | Action::Hold { .. } => {
                self.playing = false;
                self.calm_since = Some(at);
            }
            Action::Park { round } => {
                self.parked.insert(*round);
                self.round = None;
            }
            Action::Resume { round } => {
                self.parked.remove(round);
                self.round = Some((*round, Unit::default(), true));
            }
            Action::Log(note) => match note.what {
                What::Park(round) if note.why == Why::Revised => {
                    self.aside.insert(round);
                }
                What::CutOff(_) => self.cutoff = note.why == Why::Heard,
                What::Interrupt(round) | What::Finish(round) => {
                    self.parked.remove(&round);
                    self.round.take_if(|(of, _, _)| *of == round);
                }
                What::Ignore if note.why == Why::Odd(crate::Odd::PlayTimeout) => {
                    self.playing = false;
                    if let Some((_, _, played)) = self.round.as_mut() {
                        *played = true;
                    }
                    self.calm_since = Some(at);
                }
                _ => {}
            },
            _ => {}
        }
        Vec::new()
    }
}

/// 照记录逐条对。`queues` 留着跑完以后的样子（调用者拿它和场控里留着的比）。
pub(super) fn check_units(record: &[(u64, Item)], queues: &mut Queues) -> Vec<String> {
    let mut problems = Vec::new();
    let mut heard = Ledger::default();
    // 正在播的是哪一句：只有它的「播完了、停了」才算场上空了。
    let mut playing = None;
    for (at, item) in record {
        match item {
            Item::In(event) => {
                let so_far = heard.so_far(*at).unwrap_or(0);
                heard.event(*at, event);
                let so_far = so_far.max(heard.so_far(*at).unwrap_or(0));
                let round = queues.round.as_mut().map(|(_, unit, _)| unit);
                for unit in queues.texts.iter_mut().chain(round) {
                    unit.heard = unit.heard.max(so_far);
                }
                if let Event::PlayStarted { id } | Event::PlayEnded { id } = event
                    && playing == Some(*id)
                    && let Some((_, _, played)) = queues.round.as_mut()
                {
                    *played = true;
                }
                if let Event::PlayEnded { id } | Event::PlayStopped { id, .. } = event
                    && playing == Some(*id)
                {
                    playing = None;
                    queues.playing = false;
                    queues.calm_since = Some(*at);
                }
                queues.event(*at, event);
            }
            Item::Out(action) => {
                match action {
                    Action::Play { id } => playing = Some(*id),
                    Action::Hold { .. } | Action::Stop => playing = None,
                    _ => {}
                }
                problems.extend(queues.action(*at, action, &heard));
            }
        }
    }
    problems
}
