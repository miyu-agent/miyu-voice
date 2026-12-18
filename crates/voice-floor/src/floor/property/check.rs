//! 性质测试的检查：照事件和动作的记录核对间隔表、不插话、人声打断时攒够的人声、每一轮都收尾；人一开口就停下的句子
//! （施工 LV-62，`check_onset`）只在开口时停、离人声结束 300 毫秒以后才重播、因为短的一声只重来一次。

use std::collections::{BTreeMap, VecDeque};

use super::Item;
use crate::{Action, Event, Kind, POSTS_MAX, Reason, What};

/// 人声的记账，照施工单 LV-6 第二节乙的规则独立算一遍：时刻夹到事件到的时刻，不倒退。
#[derive(Default)]
struct Ledger {
    voice: bool,
    heard: u64,
    since: Option<u64>,
    last: u64,
    end: Option<u64>,
}

impl Ledger {
    /// 一个听的事件，`now` 是它到的时刻。
    fn event(&mut self, now: u64, event: &Event) {
        match *event {
            Event::Onset { at } if !self.voice => {
                let at = at.min(now);
                (self.voice, self.heard, self.since, self.last) = (true, 0, Some(at), at);
            }
            Event::Pause { at } if self.voice => {
                if let Some(since) = self.since.take() {
                    let at = at.min(now).max(self.last);
                    self.heard += at - since;
                    self.last = at;
                }
            }
            Event::Resume { at } if self.voice && self.since.is_none() => {
                let at = at.min(now).max(self.last);
                (self.since, self.last) = (Some(at), at);
            }
            Event::Quiet { at } => {
                let mut end = at.min(now);
                if self.voice {
                    end = end.max(self.last);
                }
                self.end = Some(self.end.map_or(end, |before| before.max(end)));
                self.voice = false;
            }
            _ => {}
        }
    }

    /// 到 `now` 这一次人声区间攒了多少毫秒的人声；没有人在说是 `None`。
    fn so_far(&self, now: u64) -> Option<u64> {
        self.voice
            .then(|| self.heard + self.since.map_or(0, |since| now.saturating_sub(since)))
    }

    /// 人声引起的停下、打断、让它播完：这一次人声区间里攒的人声不少于默认的 `cut_after`（800 毫秒）。
    fn check_cut(&self, at: u64, what: What, problems: &mut Vec<String>) {
        match self.so_far(at) {
            Some(so_far) if so_far >= 800 => {}
            so_far => problems.push(format!("{at}: {what:?} after only {so_far:?} ms of voice")),
        }
    }
}

/// 由文字引起的轮（含补上名字的）要等人声静够 1500 毫秒。
pub(super) fn check_settled(
    at: u64,
    reason: Reason,
    voice_end: Option<u64>,
    problems: &mut Vec<String>,
) {
    let by_text = matches!(
        reason,
        Reason::Paid | Reason::Named | Reason::Plain | Reason::Thanks
    );
    if by_text
        && let Some(end) = voice_end
        && at < end + 1_500
    {
        problems.push(format!(
            "{at}: {reason:?} round only {} ms after a voice",
            at - end
        ));
    }
}

/// 按事件和动作的记录核对间隔表和不插话；交回违反的地方。
pub(super) fn check(record: &[(u64, Item)]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut heard = Ledger::default();
    let mut sentence_round: BTreeMap<u64, u64> = BTreeMap::new();
    let mut to_person: BTreeMap<u64, bool> = BTreeMap::new();
    let mut spoken: BTreeMap<u64, u64> = BTreeMap::new();
    // 正在播：编号、轮、开始的时间。
    let mut playing: Option<(u64, u64, u64)> = None;
    // AI 上一个声音结束：时间、轮。
    let mut ai_end: Option<(u64, u64)> = None;
    for (at, item) in record {
        let at = *at;
        if let Item::In(event) = item {
            heard.event(at, event);
        }
        let voice = heard.voice;
        let voice_end = heard.end;
        match item {
            Item::Out(Action::Log(note)) if note.why == crate::Why::Persisted => {
                heard.check_cut(at, note.what, &mut problems);
            }
            Item::In(Event::Sentence(sentence)) => {
                sentence_round.entry(sentence.id).or_insert(sentence.round);
            }
            Item::In(Event::PlayStarted { id }) => {
                if let Some(current) = playing.as_mut()
                    && current.0 == *id
                    && current.2 <= at
                {
                    current.2 = at;
                }
            }
            Item::In(Event::PlayEnded { id } | Event::PlayStopped { id, .. }) => {
                if playing.is_some_and(|(current, _, _)| current == *id) {
                    end_playing(&mut playing, at, &mut ai_end, &mut spoken);
                }
            }
            Item::Out(Action::Start(start)) => {
                // 主人的单位（施工 LV-43）和人对 AI 说话一样照「回应说话的人」那一行。
                to_person.insert(
                    start.round,
                    matches!(start.reason, Reason::Addressed | Reason::Owner),
                );
                check_settled(at, start.reason, voice_end, &mut problems);
            }
            Item::Out(Action::Merge { round, .. }) => {
                to_person.insert(*round, true);
            }
            Item::Out(Action::Stop | Action::Hold { .. }) => {
                end_playing(&mut playing, at, &mut ai_end, &mut spoken);
            }

            // 一轮说够了（施工 LV-23）只在没有在播的句子时收住，不在一句中间切。
            Item::Out(Action::Capped { round, .. }) if playing.is_some() => {
                problems.push(format!(
                    "{at}: round {round} capped while a sentence was playing"
                ));
            }
            Item::Out(Action::Log(note))
                if note.why == crate::Why::Odd(crate::Odd::PlayTimeout) =>
            {
                end_playing(&mut playing, at, &mut ai_end, &mut spoken);
            }
            Item::Out(Action::Play { id }) => {
                let round = sentence_round.get(id).copied().unwrap_or(u64::MAX);
                if voice {
                    problems.push(format!("{at}: played {id} while someone was speaking"));
                }
                if playing.is_some() {
                    problems.push(format!("{at}: played {id} while another was playing"));
                }
                let same = ai_end.is_some_and(|(_, previous)| previous == round);
                if !same {
                    let replying = to_person.get(&round).copied().unwrap_or(false);
                    let ai_at = ai_end.map(|(end, _)| end);
                    match voice_end {
                        Some(end) if replying && ai_at.is_none_or(|ai| end >= ai) => {
                            if at < end + 200 {
                                problems
                                    .push(format!("{at}: {id} only {} ms after a voice", at - end));
                            }
                        }
                        _ => {
                            let from = voice_end.max(ai_at);
                            let long = ai_end.is_some_and(|(_, previous)| {
                                spoken.get(&previous).copied().unwrap_or(0) >= 15_000
                            });
                            let need = if long { 2_000 } else { 1_000 };
                            if let Some(from) = from
                                && at < from + need
                            {
                                problems.push(format!(
                                    "{at}: {id} only {} ms after the last sound (need {need})",
                                    at - from
                                ));
                            }
                        }
                    }
                }
                playing = Some((*id, round, at));
            }
            _ => {}
        }
    }
    problems
}

/// 人一开口就停下的句子（施工 LV-62，原因记「开口」的 `Hold`）：只在刚交进来一个开口时停；之后再播它离人声结束不少于
/// 300 毫秒；同一句因为短的一声重播过以后不再在开口时停（这一轮留着以后不算）。交回违反的地方。
pub(super) fn check_onset(record: &[(u64, Item)]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut heard = Ledger::default();
    // 开口时停下的句子：编号、重播过没有。留着一轮以后清掉（之后再播不受「只重来一次」管）。
    let mut stopped: BTreeMap<u64, bool> = BTreeMap::new();
    let mut after_onset = false;
    for (at, item) in record {
        let at = *at;
        match item {
            Item::In(event) => {
                heard.event(at, event);
                after_onset = matches!(event, Event::Onset { .. });
            }
            Item::Out(Action::Log(note)) if note.why == crate::Why::Onset => {
                if let What::Hold(id) = note.what {
                    if !after_onset {
                        problems.push(format!("{at}: {id} held at onset without an onset"));
                    }
                    if stopped.insert(id, false) == Some(true) {
                        problems.push(format!("{at}: {id} held at onset again after a replay"));
                    }
                }
            }
            Item::Out(Action::Park { .. }) => stopped.clear(),
            Item::Out(Action::Play { id }) => {
                if let Some(replayed) = stopped.get_mut(id) {
                    *replayed = true;
                    if let Some(end) = heard.end
                        && at < end + 300
                    {
                        problems.push(format!("{at}: {id} replayed {} ms after a voice", at - end));
                    }
                }
            }
            Item::Out(_) => {}
        }
    }
    problems
}

/// 正在播的那一句到头了：记下这一轮说了多久、AI 的声音什么时候结束。
fn end_playing(
    playing: &mut Option<(u64, u64, u64)>,
    at: u64,
    ai_end: &mut Option<(u64, u64)>,
    spoken: &mut BTreeMap<u64, u64>,
) {
    if let Some((_, round, started)) = playing.take() {
        *spoken.entry(round).or_insert(0) += at.saturating_sub(started);
        *ai_end = Some((at, round));
    }
}

/// 每一轮都收尾了，并且离和它有关的最后一个事件不超过 80 秒；只看 `before` 以前开始的。
pub(super) fn check_rounds(record: &[(u64, Item)], before: u64) -> Vec<String> {
    let mut problems = Vec::new();
    let mut sentence_round: BTreeMap<u64, u64> = BTreeMap::new();
    let mut last: BTreeMap<u64, u64> = BTreeMap::new();
    let mut closed: BTreeMap<u64, u64> = BTreeMap::new();
    let mut parked: std::collections::BTreeSet<u64> = std::collections::BTreeSet::new();
    for (at, item) in record {
        let touch = match item {
            Item::Out(Action::Start(start)) => Some(start.round),
            Item::In(Event::Sentence(sentence)) => {
                sentence_round.entry(sentence.id).or_insert(sentence.round);
                Some(sentence.round)
            }
            Item::In(
                Event::RoundStarted { round }
                | Event::ToolStarted { round }
                | Event::ToolReturned { round }
                | Event::RoundEnded { round },
            ) => Some(*round),
            Item::In(
                Event::PlayStarted { id } | Event::PlayEnded { id } | Event::PlayStopped { id, .. },
            )
            | Item::Out(Action::Play { id }) => sentence_round.get(id).copied(),
            // 留着的轮（施工 LV-47）等多久不算：留着的时候作废、收尾的照留下以前的最后一个事件算；接着说算一个事件。
            Item::Out(Action::Park { round }) => {
                parked.insert(*round);
                None
            }
            Item::Out(Action::Resume { round }) => {
                parked.remove(round);
                Some(*round)
            }
            Item::Out(Action::Interrupt { round, .. }) => {
                let end = if parked.contains(round) {
                    last.get(round).copied().unwrap_or(*at)
                } else {
                    *at
                };
                closed.entry(*round).or_insert(end);
                None
            }
            Item::Out(Action::Log(note)) => {
                if let What::Finish(round) = note.what {
                    let end = if parked.contains(&round) {
                        last.get(&round).copied().unwrap_or(*at)
                    } else {
                        *at
                    };
                    closed.entry(round).or_insert(end);
                }
                None
            }
            _ => None,
        };
        if let Some(round) = touch
            && last.contains_key(&round) | matches!(item, Item::Out(Action::Start(_)))
            && !closed.contains_key(&round)
        {
            last.insert(round, *at);
        }
    }
    for (round, at) in &last {
        match closed.get(round) {
            Some(end) if end - at <= 80_000 => {}
            Some(end) => problems.push(format!(
                "round {round} closed {} ms after its last event",
                end - at
            )),
            None if *at < before => {
                problems.push(format!("round {round} never closed (last event at {at})"));
            }
            None => {}
        }
    }
    problems
}

/// 换会话（施工 LV-11）：`Switch` 以后、下一个交进来的事件（包括「到点了」）以前，不交「开始一轮」；切换以后开始的轮
/// 回的行，没有一行是切换以前交进来的（判断完的话、文字）。
pub(super) fn check_switch(record: &[(u64, Item)]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut old: Vec<String> = Vec::new();
    let mut just_switched = None;
    for (at, item) in record {
        match item {
            Item::In(event) => {
                just_switched = None;
                match event {
                    Event::Judged(judged) => seen.push(judged.line.clone()),
                    Event::Written(written) => seen.push(written.id.clone()),
                    Event::Follow { id, .. } => seen.push(id.clone()),
                    Event::Switch { .. } => {
                        just_switched = Some(*at);
                        old.append(&mut seen);
                    }
                    _ => {}
                }
            }
            Item::Out(Action::Start(start)) => {
                if let Some(switched) = just_switched {
                    problems.push(format!(
                        "round {} started at {at} right after the switch at {switched}",
                        start.round
                    ));
                }
                if let Some(line) = start.lines.iter().find(|line| old.contains(line)) {
                    problems.push(format!(
                        "round {} at {at} answers {line}, which came before a switch",
                        start.round
                    ));
                }
            }
            Item::Out(_) => {}
        }
    }
    problems
}

/// 照规则另记的两类队（施工 LV-36）：编号、报过好没有。
#[derive(Default)]
pub(super) struct Queues {
    paid: VecDeque<(String, bool)>,
    texts: VecDeque<(String, bool)>,
    owners: VecDeque<(String, bool)>,
    /// 开了轮的单位有几个。
    pub(super) started: usize,
    /// 撤掉的单位有几个。
    pub(super) withdrawn: usize,
}

impl Queues {
    /// 两类队各有几个。
    pub(super) fn lengths(&self) -> (usize, usize, usize) {
        (self.paid.len(), self.texts.len(), self.owners.len())
    }

    fn has(&self, id: &str) -> bool {
        self.paid
            .iter()
            .chain(&self.texts)
            .chain(&self.owners)
            .any(|(of, _)| of == id)
    }

    fn add(&mut self, id: &str, kind: &Kind) {
        if self.has(id) {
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
        queue.push_back((id.to_string(), false));
    }
}

/// 单位（施工 LV-36）：开轮的单位一定是它那一类的队头、报过好、没撤；同一类照交来的先后开；单位只因为开轮、撤掉、「让它停」、
/// 换会话、队满了丢最早的而离开队。`queues` 留着跑完以后的样子（调用者拿它和场控里留着的比）。
pub(super) fn check_units(record: &[(u64, Item)], queues: &mut Queues) -> Vec<String> {
    let mut problems = Vec::new();
    for (at, item) in record {
        match item {
            Item::In(Event::Written(written)) => queues.add(&written.id, &written.kind),
            Item::In(Event::Follow { id, kind }) => queues.add(id, kind),
            Item::In(Event::Ready { id }) => {
                for unit in queues
                    .paid
                    .iter_mut()
                    .chain(queues.texts.iter_mut())
                    .chain(queues.owners.iter_mut())
                {
                    if unit.0 == *id {
                        unit.1 = true;
                    }
                }
            }
            Item::In(Event::Withdraw { id }) => {
                if queues.has(id) {
                    queues.withdrawn += 1;
                }
                queues.paid.retain(|(of, _)| of != id);
                queues.texts.retain(|(of, _)| of != id);
                queues.owners.retain(|(of, _)| of != id);
            }
            Item::In(Event::Hush | Event::Switch { .. }) => {
                queues.paid.clear();
                queues.texts.clear();
                queues.owners.clear();
            }
            Item::Out(Action::Start(start)) => {
                let queue = match start.reason {
                    Reason::Paid => &mut queues.paid,
                    Reason::Named | Reason::Plain => &mut queues.texts,
                    Reason::Owner => &mut queues.owners,
                    _ => continue,
                };
                let head = queue.pop_front();
                match (head, start.lines.as_slice()) {
                    (Some((id, true)), [line]) if id == *line => queues.started += 1,
                    (head, lines) => problems.push(format!(
                        "{at}: round {} ({:?}) answers {lines:?}, but the head of its line was {head:?}",
                        start.round, start.reason
                    )),
                }
            }
            _ => {}
        }
    }
    problems
}
