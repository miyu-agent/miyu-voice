//! 每一步都要成立的几条，只照宿主看见的事另外记一份账来对，不看状态机里面。

use std::collections::{BTreeMap, BTreeSet};

use crate::{Action, Event, ITEMS_MAX, NEARLY_MS, Outcome, QUIET_MS, RECOGNISE_MS, RETRY_MS, Step};

/// 一段人声：什么时候结束的，有没有结果。
#[derive(Default)]
struct Voice {
    since: u64,
    ended: Option<u64>,
    known: bool,
}

impl Voice {
    /// 还在说，或者还在等它认出来。
    fn counts(&self, now: u64) -> bool {
        let waiting = |ended| !self.known && now < ended + RECOGNISE_MS;
        self.ended.is_none_or(waiting)
    }
}

/// 一轮有过的事。
#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Is {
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
}

#[derive(Default)]
struct Round {
    items: Vec<u64>,
    /// 第几件事的时候开的。
    order: u64,
    /// 并进来了的话。
    joined: BTreeSet<u64>,
    is: BTreeSet<Is>,
    /// 想的时候听到、留给下一轮的话。
    later: BTreeSet<u64>,
    /// 完整念完的。
    read: String,
}

impl Round {
    /// 还在想：没念过，也没有在用工具。
    fn is_thinking(&self) -> bool {
        let working = self.is.contains(&Is::Working) && !self.is.contains(&Is::Over);
        !working && !self.is.contains(&Is::Said)
    }
}

#[derive(Default)]
pub(super) struct Checks {
    order: u64,
    voices: BTreeMap<u64, Voice>,
    /// 每一条内容的结局，和付费的名字。
    outcomes: BTreeMap<u64, Option<Outcome>>,
    names: BTreeMap<u64, String>,
    /// 安静期里也会开始想的。
    calls: BTreeSet<u64>,
    rounds: BTreeMap<u64, Round>,
    pub(super) wrote: BTreeMap<(u64, u64), String>,
    said: BTreeMap<(u64, u64), u8>,
    /// 最近一句认出来的话：第几件事、编号。
    words: Option<(u64, u64)>,
    /// 是人说的一句话。
    spoken: BTreeSet<u64>,
    /// 这一件事不该作废的一轮（规则 2）。
    spared: Option<u64>,
    quiet: Option<u64>,
    retry: u64,
    /// 正在念的这一句什么时候念完（报过的）。
    pub(super) ends: Option<u64>,
    counts: BTreeMap<&'static str, u64>,
}

impl Checks {
    fn count(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }

    pub(super) fn summary(&self) -> String {
        format!("{:?}", self.counts)
    }

    /// 这一轮写的一句：一半的时候带着要念到的一个名字。
    pub(super) fn line(&self, round: u64, mut chance: impl FnMut(u64) -> bool) -> String {
        let mut text = String::from("说一句");
        for id in self.rounds.get(&round).iter().flat_map(|one| &one.items) {
            if let Some(name) = self.names.get(id).filter(|_| chance(50)) {
                text.push_str(name);
            }
        }
        text
    }

    /// 有人在说话，或者刚说完还没认完。
    fn hearing(&self, now: u64) -> bool {
        self.voices.values().any(|voice| voice.counts(now))
    }

    pub(super) fn before(&mut self, now: u64, event: &Event) {
        self.order += 1;
        if self.quiet.is_some_and(|until| until <= now) {
            self.quiet = None;
        }
        self.think(event);
        match event {
            Event::Voice { voice } => {
                let since = now;
                let new = Voice {
                    since,
                    ..Voice::default()
                };
                self.voices.insert(*voice, new);
            }
            Event::Hush { voice } => {
                self.voice(*voice, |one| one.ended = Some(now));
            }
            Event::Unheard { voice } => self.voice(*voice, |one| one.known = true),
            Event::Heard {
                voice,
                id,
                owner,
                named,
                stop,
                ..
            } => {
                self.voice(*voice, |one| one.known = true);
                self.outcomes.insert(*id, None);
                self.words = Some((self.order, *id));
                self.spoken.insert(*id);
                if *stop {
                    self.quiet(now);
                } else if *owner && *named {
                    self.calls.insert(*id);
                }
            }
            Event::Text { id } => {
                self.outcomes.insert(*id, None);
            }
            Event::Paid { id, names } => {
                self.outcomes.insert(*id, None);
                self.calls.insert(*id);
                if let [name] = &names[..] {
                    self.names.insert(*id, name.clone());
                }
            }
            Event::Stop => self.quiet(now),
            Event::Talk | Event::Scene => self.quiet = None,
            Event::Tick => {}
            Event::Foreign { round, id, owner } => {
                self.count("外面开的");
                self.outcomes.insert(*id, None);
                if *owner {
                    self.quiet = None;
                }
                let new = Round {
                    items: vec![*id],
                    order: self.order,
                    is: BTreeSet::from([Is::Foreign]),
                    ..Round::default()
                };
                self.rounds.insert(*round, new);
            }
            Event::Round { round, step } => self.step(now, *round, step),
        }
        self.voices.retain(|_, voice| voice.counts(now));
    }

    fn voice(&mut self, voice: u64, change: impl FnOnce(&mut Voice)) {
        if let Some(one) = self.voices.get_mut(&voice) {
            change(one);
        }
    }

    fn quiet(&mut self, now: u64) {
        self.quiet = Some(now + QUIET_MS);
        // 停之前就有的，安静期里不再叫得动它。
        self.calls.clear();
    }

    fn step(&mut self, now: u64, round: u64, step: &Step) {
        let Some(one) = self.rounds.get_mut(&round) else {
            return;
        };
        match step {
            Step::Read { line } => one.read.push_str(&self.wrote[&(round, *line)]),
            Step::Joined { id, joined: true } => {
                one.joined.insert(*id);
            }
            Step::Failed => {
                one.is.insert(Is::Over);
                self.retry = now + RETRY_MS;
            }
            Step::Working => {
                one.is.insert(Is::Working);
            }
            Step::Wrote { .. } => {
                one.is.insert(Is::Written);
            }
            Step::Ended | Step::Silent => {
                one.is.insert(Is::Over);
            }
            _ => {}
        }
    }

    /// 规则 2 的账：想着的那一轮听到这句话该不该作废。
    fn think(&mut self, event: &Event) {
        self.spared = None;
        let sounding = |known: u64| {
            let mut all = self.voices.iter();
            all.any(|(id, voice)| *id != known && voice.ended.is_none())
        };
        let (words, called, sounding) = match event {
            Event::Heard { stop: true, .. } => return,
            Event::Heard {
                voice,
                id,
                named,
                same,
                ..
            } => {
                let own = self.voices.get(voice);
                let own = own.is_some_and(|one| one.ended.is_none());
                (Some(*id), *named || *same, own || sounding(*voice))
            }
            Event::Voice { .. } | Event::Hush { .. } | Event::Unheard { .. } | Event::Tick => {
                (None, false, false)
            }
            _ => return,
        };
        let last = self.rounds.iter_mut().max_by_key(|(_, one)| one.order);
        let Some((&round, one)) = last.filter(|(_, one)| one.is_thinking()) else {
            return;
        };
        if one.is.contains(&Is::Foreign) {
            one.later
                .extend(words.filter(|_| one.is.contains(&Is::Over)));
            return;
        }
        if one.is.contains(&Is::Kept) && !called && !(one.is.contains(&Is::Written) && sounding) {
            one.later.extend(words);
            self.spared = Some(round);
        } else if words.is_some() {
            one.is.insert(Is::Void);
        }
    }

    pub(super) fn action(&mut self, now: u64, action: &Action, running: Option<u64>) {
        match action {
            Action::Open {
                round,
                items,
                names,
                ..
            } => {
                self.count("开");
                self.open(now, *round, items, names);
            }
            Action::Say { round, line } => {
                self.count("念");
                self.say(now, *round, *line);
            }
            Action::Join { round, id } => {
                self.count("并");
                assert_eq!(running, Some(*round), "并进的是还在做的");
                if let Some(one) = self.rounds.get_mut(round) {
                    one.items.push(*id);
                }
            }
            Action::Settle { id, outcome } => {
                self.count(match outcome {
                    Outcome::Answered => "回过了",
                    Outcome::Silent => "不说",
                    Outcome::Dropped => "没回",
                });
                let old = self.outcomes.insert(*id, Some(*outcome));
                assert_eq!(old, Some(None), "{id} 只有一个结局");
                if let (Some(name), Outcome::Answered) = (self.names.get(id), outcome) {
                    let thanked = |one: &Round| one.items.contains(id) && one.read.contains(name);
                    assert!(self.rounds.values().any(thanked), "{id} 没念到名字");
                }
            }
            Action::Interrupt { round } => {
                assert_ne!(self.spared, Some(*round), "要回弹幕的，说话不作废");
                self.count("打断");
                // 安静期里外面开的，当场不要的：手上的还是原来那一轮。
                self.rounds
                    .retain(|id, one| id != round || one.order != self.order);
            }
            Action::Hush => self.ends = None,
            Action::Cut { .. } => self.count("作废一句"),
        }
    }

    fn open(&mut self, now: u64, round: u64, items: &[u64], names: &[String]) {
        assert!(!self.hearing(now), "有人在说话、还没认完，不开始想");
        assert!(items.len() <= ITEMS_MAX);
        let distinct: BTreeSet<u64> = items.iter().copied().collect();
        assert_eq!(distinct.len(), items.len());
        for id in items {
            assert_eq!(self.outcomes.get(id), Some(&None), "{id} 已经有结局了");
        }
        if let Some(until) = self.quiet.filter(|until| *until > now) {
            let called = items.iter().any(|id| self.calls.contains(id));
            assert!(called, "安静期到 {until}，没有人叫它");
        }
        for name in names {
            let its = |id: &u64| self.names.get(id) == Some(name);
            assert!(items.iter().any(its), "要补的名字是这一轮里的");
            self.count("补名字");
        }
        let kept = items.iter().any(|id| !self.spoken.contains(id));
        let kept = kept.then_some(Is::Kept);
        let new = Round {
            items: items.to_vec(),
            order: self.order,
            is: kept.into_iter().collect(),
            ..Round::default()
        };
        self.rounds.insert(round, new);
    }

    fn say(&mut self, now: u64, round: u64, line: u64) {
        assert!(!self.hearing(now), "有人在说话、还没认完，不念");
        self.ends = None;
        let one = &self.rounds[&round];
        assert!(
            !one.is.contains(&Is::Void),
            "第 {round} 轮听到叫它的、说同一件事的、等了太久的，不该再念"
        );
        let later = one.later.clone();
        if !later.is_empty() {
            self.count("写好等到了");
        }
        let one = &self.rounds[&round];
        if let Some((order, id)) = self.words {
            let heard = one.order >= order || one.joined.contains(&id) || later.contains(&id);
            assert!(heard, "第 {round} 轮没听到最近那句话 {id}");
        }
        // 还没有结局的话，不是这一轮知道的，就是念过的哪一轮回的。
        let its = |id: &u64, (at, one): (&u64, &Round)| {
            (*at == round || one.is.contains(&Is::Said)) && one.items.contains(id)
        };
        for id in &self.spoken {
            let known = later.contains(id) || self.rounds.iter().any(|round| its(id, round));
            assert!(known, "第 {round} 轮不知道还没回的那句话 {id}");
        }
        if let Some(one) = self.rounds.get_mut(&round) {
            one.is.insert(Is::Said);
        }
        let times = self.said.entry((round, line)).or_default();
        *times += 1;
        assert!(*times <= 2, "一句最多念两遍");
    }

    pub(super) fn after(&mut self, now: u64, playing: Option<(u64, u64)>, idle: bool) {
        // 有人声就没有在念，除非人声开始的时候剩不到半秒。
        let speaking = self.voices.values().filter(|one| one.ended.is_none());
        if let (Some(since), Some(_)) = (speaking.map(|one| one.since).min(), playing) {
            let nearly = self.ends.is_some_and(|ends| ends < since + NEARLY_MS);
            assert!(nearly, "有人声的时候还在念");
        }
        // 安静下来，有新的内容就一定在想了；安静期里只看叫它的。
        if idle && !self.hearing(now) && now >= self.retry {
            let quiet = self.quiet.is_some();
            let stuck = |(id, outcome): (&u64, &Option<Outcome>)| {
                outcome.is_none() && (!quiet || self.calls.contains(id))
            };
            assert!(!self.outcomes.iter().any(stuck), "卡住了");
        }
        // 账只留用得着的，走几十万步也快。
        self.outcomes.retain(|_, outcome| outcome.is_none());
        self.spoken.retain(|id| self.outcomes.contains_key(id));
        let oldest = self.rounds.iter().min_by_key(|(_, one)| one.order);
        if let (Some((&round, _)), true) = (oldest, self.rounds.len() > 8) {
            self.rounds.remove(&round);
        }
    }

    pub(super) fn finish(&self) {
        assert!(self.outcomes.is_empty(), "{:?} 没有结局", self.outcomes);
    }
}
