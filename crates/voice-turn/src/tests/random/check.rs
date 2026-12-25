//! 每一步都要成立的几条，只照宿主看见的事另外记一份账来对，不看状态机里面。

use std::collections::{BTreeMap, BTreeSet};

use crate::{AGAIN_MAX, Action, Event, ITEMS_MAX, NEARLY_MS, Outcome, QUIET_MS, RETRY_MS, Step};

use super::note::{Is, Round, Voice};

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
    /// 弹幕、付费的，和没念完一整句、又交给它几次（规则 7）。
    chats: BTreeMap<u64, u8>,
    /// 弹幕、付费的，写好了没念又重新想过几次（规则 2）。
    anew: BTreeMap<u64, u8>,
    /// 这一件事是让它停、换场景。
    stops: bool,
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

    /// 这一轮用着工具，或者是外面开的。
    pub(super) fn is_at_work(&self, round: u64) -> bool {
        let of = self.rounds.get(&round);
        of.is_some_and(|one| one.is.contains(&Is::Working) || one.is.contains(&Is::Foreign))
    }

    /// 还没有结局。
    fn is_open(&self, id: u64) -> bool {
        self.outcomes.get(&id) == Some(&None)
    }

    /// 写好了还没念过，想的时候听到过没并进来的话；积得太多挤掉了的不算。
    fn is_behind(&self, one: &Round) -> bool {
        let shut = [Is::Foreign, Is::Shut, Is::Void, Is::Failed];
        let shut = shut.iter().any(|is| one.is.contains(is));
        let mut later = one.later.difference(&one.joined);
        one.is.contains(&Is::Written)
            && !shut
            && one.is_thinking()
            && later.any(|id| self.is_open(*id))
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
        let stop = matches!(event, Event::Heard { stop: true, .. });
        self.stops = stop || matches!(event, Event::Stop | Event::Scene);
        if self.stops {
            let last = self.rounds.values_mut().max_by_key(|one| one.order);
            if let Some(one) = last {
                one.is.insert(Is::Shut);
            }
        }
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
                self.chats.insert(*id, 0);
            }
            Event::Paid { id, names } => {
                self.outcomes.insert(*id, None);
                // 让它停的也算来过一次，这里不数它的次数。
                self.chats.insert(*id, AGAIN_MAX);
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
        let own = self.rounds.get(&round).map_or(0, |one| one.order);
        let mut all = self.rounds.values();
        let left = all.any(|one| one.is.contains(&Is::Foreign) && one.order > own);
        let Some(one) = self.rounds.get_mut(&round) else {
            return;
        };
        let shut = left || one.is.contains(&Is::Over) || one.is.contains(&Is::Shut);
        if matches!(step, Step::Wrote { .. }) && !shut || *step == Step::Scrapped && !left {
            one.is.insert(Is::Wrote);
        }
        match step {
            Step::Read { line } => one.read.push_str(&self.wrote[&(round, *line)]),
            Step::Joined { id, joined: true } => {
                one.joined.insert(*id);
                one.is.remove(&Is::Deaf);
            }
            Step::Joined { .. } => {
                one.is.insert(Is::Shut);
            }
            Step::Failed => {
                one.is.insert(Is::Failed);
                one.is.insert(Is::Over);
                self.retry = now + RETRY_MS;
            }
            Step::Working => one.is.extend([Is::Working]),
            Step::Wrote { .. } => one.is.extend([Is::Written]),
            Step::Scrapped => one.is.extend((!left).then_some(Is::Deaf)),
            Step::Silent => {
                let knew = !one.is.contains(&Is::Deaf);
                one.is.extend(knew.then_some(Is::Silent));
                one.is.insert(Is::Over);
            }
            Step::Ended => {
                one.is.insert(Is::Over);
            }
            Step::Reading { .. } => {}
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

    /// 规则 7：最后要回 `id` 的那一轮（连同接过它的、外面开的几轮）写好过，可一整句都没念完。`strict` 的不算
    /// 它选择不说的；不然宁可多认：后面外面开的可能没有接过它，念完的不看。
    fn is_unheard(&self, id: u64, strict: bool) -> bool {
        let with = self.rounds.values().filter(|one| one.items.contains(&id));
        let Some(last) = with.map(|one| one.order).max() else {
            return false;
        };
        let its =
            |one: &&Round| one.order == last || (one.order > last && one.is.contains(&Is::Foreign));
        let its: Vec<&Round> = self.rounds.values().filter(its).collect();
        let is = |what: Is| its.iter().any(|one| one.is.contains(&what));
        let unread = |one: &&Round| one.read.is_empty() || !(strict || one.order == last);
        let began = strict || its.iter().any(|one| one.began());
        is(Is::Wrote) && began && !(strict && is(Is::Silent)) && its.iter().all(unread)
    }

    /// 规则 7：没念完一整句、没让它停、不是它选择不说的弹幕，再来的次数用完以前一定会再交，所以这时候不会有结局。
    fn chat_settled(&mut self, id: u64, outcome: Outcome) {
        let waiting = self.outcomes.values().filter(|one| one.is_none()).count();
        let Some(again) = self.chats.remove(&id).filter(|_| !self.stops) else {
            return;
        };
        if outcome != Outcome::Dropped {
            assert!(!self.is_unheard(id, true), "{id} 没念完一整句，不算回过");
        } else if waiting < ITEMS_MAX {
            assert!(again >= AGAIN_MAX, "{id} 再来的次数还没用完");
            self.count("来够了");
        }
    }

    pub(super) fn action(&mut self, now: u64, action: &Action, running: Option<u64>) {
        match action {
            Action::Open {
                round,
                items,
                names,
                unheard,
                ..
            } => {
                self.count("开");
                for id in unheard {
                    assert!(items.contains(id));
                    if self.is_unheard(*id, false) {
                        self.count("没念完再交");
                        let again = self.chats.entry(*id).or_default();
                        *again = again.saturating_add(1);
                    }
                }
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
                // 重新想的时候积得放不下，听到的话可能当场挤掉，先记下。
                if *outcome == Outcome::Dropped && !self.hearing(now) {
                    let last = self.rounds.iter().max_by_key(|(_, one)| one.order);
                    let behind = last.filter(|(_, one)| self.is_behind(one));
                    let behind = behind.map(|(&round, _)| round);
                    let one = behind.and_then(|round| self.rounds.get_mut(&round));
                    if let Some(one) = one {
                        one.is.insert(Is::Behind);
                    }
                }
                self.count(match outcome {
                    Outcome::Answered => "回过了",
                    Outcome::Silent => "不说",
                    Outcome::Dropped => "没回",
                });
                let old = self.outcomes.insert(*id, Some(*outcome));
                assert_eq!(old, Some(None), "{id} 只有一个结局");
                self.chat_settled(*id, *outcome);
                if let (Some(name), Outcome::Answered) = (self.names.get(id), outcome) {
                    let thanked = |one: &Round| one.items.contains(id) && one.read.contains(name);
                    assert!(self.rounds.values().any(thanked), "{id} 没念到名字");
                }
            }
            Action::Interrupt { round } => {
                let behind = self
                    .rounds
                    .get(round)
                    .is_some_and(|one| self.is_behind(one));
                assert!(
                    self.spared != Some(*round) || behind && !self.hearing(now),
                    "要回弹幕的，还没写好、还有人在说，不作废"
                );
                self.count("打断");
                if let Some(one) = self.rounds.get_mut(round) {
                    one.is.insert(Is::Shut);
                    one.is.extend(behind.then_some(Is::Behind));
                }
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
        // 上一轮写好了没念，是因为想的时候听到了话。
        let last = self.rounds.values().max_by_key(|one| one.order);
        if let Some(last) = last.filter(|one| one.is.contains(&Is::Behind) || self.is_behind(one)) {
            let again = last.items.clone();
            for id in again.iter().filter(|id| self.chats.contains_key(id)) {
                let times = self.anew.entry(*id).or_default();
                *times += 1;
                assert!(*times <= AGAIN_MAX, "{id} 重新想的次数用完了，不会再不念");
            }
            for id in again.iter().chain(&last.later) {
                assert!(
                    !self.is_open(*id) || items.contains(id) || items.len() == ITEMS_MAX,
                    "{id} 要一起重新想"
                );
            }
            self.count("写好了又重新想");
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
        // 规则 2：想的时候听到了话，没有重新想到次数用完，不开口。
        if self.is_behind(one) {
            let chats = one.items.iter().filter(|id| self.chats.contains_key(id));
            let times = chats.map(|id| self.anew.get(id).copied().unwrap_or_default());
            let most = times.max();
            assert!(
                most.is_none_or(|most| most >= AGAIN_MAX),
                "第 {round} 轮没再想就开口"
            );
            self.count("重新想够了照念");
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
        // 写好了、安静着，不是在念就是重新想了：一直有人说话，次数用完也一定开得了口。
        let last = self.rounds.values().max_by_key(|one| one.order);
        let open = |one: &Round| one.items.iter().any(|id| self.is_open(*id));
        let ready = |one: &&Round| one.is_ready() && open(one) && !self.hearing(now);
        assert!(!last.as_ref().is_some_and(ready), "写好了，不念也不想");
        // 安静下来，有新的内容就一定在想了；安静期里只看叫它的。
        if idle && !self.hearing(now) && now >= self.retry {
            let quiet = self.quiet.is_some();
            let stuck = |(id, outcome): (&u64, &Option<Outcome>)| {
                outcome.is_none() && (!quiet || self.calls.contains(id))
            };
            assert!(!self.outcomes.iter().any(stuck), "卡住了");
        }
        // 手上没有了：最后一轮已经收尾，之后听到的话和它无关。
        let last = self.rounds.values_mut().max_by_key(|one| one.order);
        if let Some(one) = last.filter(|_| idle) {
            one.is.insert(Is::Shut);
        }
        // 账只留用得着的，走几十万步也快。
        self.outcomes.retain(|_, outcome| outcome.is_none());
        self.spoken.retain(|id| self.outcomes.contains_key(id));
        self.anew.retain(|id, _| self.outcomes.contains_key(id));
        let oldest = self.rounds.iter().min_by_key(|(_, one)| one.order);
        if let (Some((&round, _)), true) = (oldest, self.rounds.len() > 8) {
            self.rounds.remove(&round);
        }
    }

    pub(super) fn finish(&self) {
        assert!(self.outcomes.is_empty(), "{:?} 没有结局", self.outcomes);
    }
}
