//! 状态机：九条规则各一段（原文在库的文档里）。

use crate::round::{Item, Quiet, Reading, Round, State, Voice};
use crate::{
    AGAIN_MAX, Action, Event, ITEMS_MAX, Outcome, QUIET_MS, RECOGNISE_MS, RETRY_MS, Step, VOICE_MS,
};

/// 状态机。
#[derive(Debug, Default)]
pub struct Turn {
    /// 新的内容，照先后。
    fresh: Vec<Item>,
    round: Option<Round>,
    rounds: u64,
    voices: Vec<Voice>,
    /// 安静期到什么时候。
    quiet: Option<u64>,
    /// 出错以后什么时候重试。
    retry: Option<u64>,
    /// 出过一次错，还没有哪一轮好好结束。
    failed: bool,
    out: Vec<Action>,
}

impl Turn {
    /// 此刻 `now`（毫秒，只往前走）来了 `event`，交回要做的几件事，照先后做。
    pub fn handle(&mut self, now: u64, event: Event) -> Vec<Action> {
        while let Some(at) = self.deadline().filter(|at| *at <= now) {
            self.clock(at);
            self.go_on(at);
        }
        self.take(now, event);
        self.go_on(now);
        std::mem::take(&mut self.out)
    }

    /// 最晚什么时候要再叫一次；没有要等的是 `None`。
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        let voices = self.voices.iter().filter_map(|voice| match voice.ended {
            Some(ended) => Some(ended + RECOGNISE_MS),
            None => (!voice.long).then_some(voice.since + VOICE_MS),
        });
        voices
            .chain(self.round.as_ref().and_then(Round::work_ends))
            .chain(self.quiet)
            .chain(self.retry)
            .min()
    }

    /// 现在在做什么。
    #[must_use]
    pub fn state(&self) -> State {
        self.round.as_ref().map_or(State::Listen, Round::state)
    }

    /// 第 `round` 轮的这一句还念不念：排着的、正在念的、停下等着再念的。不念了的，它的声音可以扔了。
    #[must_use]
    pub fn is_unread(&self, round: u64, line: u64) -> bool {
        let of = self.round.iter();
        let mut lines = of.flat_map(|one| one.lines.iter().chain(&one.reading));
        lines.any(|one| one.line == (round, line))
    }

    /// 到点的事。
    fn clock(&mut self, now: u64) {
        // 规则 5：不是主人要的活做满了。
        let work_is_up = |round: &Round| round.work_ends().is_some_and(|at| at <= now);
        if self.round.as_ref().is_some_and(work_is_up) {
            self.finish_early();
        }
        self.voices
            .retain(|voice| voice.ended.is_none_or(|ended| ended + RECOGNISE_MS > now));
        let filled = |voice: &&mut Voice| {
            voice.ended.is_none() && !voice.long && voice.since + VOICE_MS <= now
        };
        if let Some(voice) = self.voices.iter_mut().find(filled) {
            voice.long = true;
            self.spoken_to(now);
        }
        if self.quiet.is_some_and(|until| until <= now) {
            self.end_quiet();
        }
        self.retry = self.retry.filter(|at| *at > now);
    }

    fn take(&mut self, now: u64, event: Event) {
        match event {
            Event::Voice { voice } => {
                self.voices.push(Voice {
                    id: voice,
                    since: now,
                    ..Voice::default()
                });
                self.pause(now);
            }
            Event::Hush { voice } => self.voice(voice, |one| one.ended = Some(now)),
            Event::Unheard { voice } => self.voice(voice, |one| one.known = true),
            Event::Heard {
                voice,
                id,
                owner,
                named,
                stop,
            } => {
                self.voice(voice, |one| one.known = true);
                if stop {
                    self.settle(id, Outcome::Dropped);
                    self.stop(now);
                } else {
                    let calls = owner && named;
                    let item = Item {
                        id,
                        owner,
                        spoken: true,
                        quiet: if calls { Quiet::Calls } else { Quiet::Along },
                        ..Item::default()
                    };
                    self.words(now, item, named);
                }
            }
            // 规则 4：不管在做什么，只记下。
            Event::Text { id } => self.fresh.push(Item {
                id,
                ..Item::default()
            }),
            Event::Paid { id, names } => self.fresh.push(Item {
                id,
                quiet: Quiet::Calls,
                paid: Some(names),
                ..Item::default()
            }),
            Event::Stop => self.stop(now),
            Event::Talk => self.end_quiet(),
            Event::Scene => self.leave(now),
            Event::Tick => {}
            Event::Foreign { round, id, owner } => {
                let item = Item {
                    id,
                    owner,
                    ..Item::default()
                };
                self.foreign(round, item);
            }
            Event::Round { round, step } => self.progress(now, round, step),
        }
    }

    /// 改一段人声记着的；结束了并且有结果的不再记着。
    fn voice(&mut self, voice: u64, change: impl FnOnce(&mut Voice)) {
        if let Some(one) = self.voices.iter_mut().find(|one| one.id == voice) {
            change(one);
        }
        self.voices.retain(|one| one.ended.is_none() || !one.known);
    }

    /// 手上这一轮的事；作废了的轮晚到的不理。念的照哪一句认：念着的时候外面可能开了一轮。
    fn progress(&mut self, now: u64, id: u64, step: Step) {
        let Some(round) = self.round.as_mut() else {
            return;
        };
        match step {
            Step::Reading { line, left_ms } => {
                if let Some(reading) = round.reading.as_mut().filter(|one| one.line == (id, line)) {
                    reading.ends = Some(now + left_ms);
                }
            }
            Step::Read { line } => {
                if let Some(reading) = round.reading.take_if(|one| one.line == (id, line)) {
                    round.read.push(reading.text);
                }
            }
            _ if round.id != id => {}
            Step::Wrote { .. } | Step::Working | Step::Failed if round.over => {}
            Step::Wrote { line, text } => round.lines.push_back(Reading {
                line: (id, line),
                text,
                ..Reading::default()
            }),
            Step::Working => {
                round.working.get_or_insert(now);
                self.join_heard();
            }
            Step::Ended | Step::Silent => round.over = true,
            Step::Failed => self.fail(now),
            Step::Joined { id, joined } => {
                round.joining.retain(|one| *one != id);
                // 规则 5：没并进去就是正好结束了，它写的是没听到这句话的。
                let is_missed = |item: &mut Item| item.id == id && !joined;
                let missed = round.items.extract_if(.., is_missed).next();
                if let Some(item) = missed {
                    round.over = true;
                    self.cut(now);
                    self.fresh.push(item);
                }
            }
        }
    }

    /// 能往下走的往下走：接着念，收尾，开始想。
    fn go_on(&mut self, now: u64) {
        self.read_on(now);
        if let Some(round) = self.round.take_if(|round| round.is_done()) {
            self.failed = false;
            self.close(round, false);
        }
        self.think();
    }

    fn settle(&mut self, id: u64, outcome: Outcome) {
        self.out.push(Action::Settle { id, outcome });
    }

    // ---- 规则 1：开始想 ----

    fn think(&mut self) {
        // 太多的留最新的，付费的一定留。
        while self.fresh.len() > ITEMS_MAX
            && let Some(at) = self.fresh.iter().position(|item| item.paid.is_none())
        {
            let item = self.fresh.remove(at);
            self.settle(item.id, Outcome::Dropped);
        }
        let quiet = self.quiet.is_some();
        let wanted = |item: &Item| !quiet || item.quiet == Quiet::Calls;
        if self.round.is_some()
            || !self.voices.is_empty()
            || self.retry.is_some()
            || !self.fresh.iter().any(wanted)
        {
            return;
        }
        let mut items = Vec::new();
        for item in std::mem::take(&mut self.fresh) {
            if (quiet && item.quiet == Quiet::Held) || items.len() == ITEMS_MAX {
                self.fresh.push(item);
            } else {
                items.push(item);
            }
        }
        self.rounds += 1;
        let owed = items.iter().filter(|item| item.again > 0);
        let names = owed.filter_map(|item| item.paid.clone()).flatten();
        self.out.push(Action::Open {
            round: self.rounds,
            items: items.iter().map(|item| item.id).collect(),
            owner: items.iter().all(|item| item.owner),
            names: names.collect(),
        });
        self.round = Some(Round {
            id: self.rounds,
            items,
            ..Round::default()
        });
    }

    /// 还没有结局的几条仍然算新的，排在这当中新来的前面。
    fn give_back(&mut self, items: Vec<Item>) {
        self.fresh.splice(0..0, items);
    }

    // ---- 规则 2、3、5：有人说话 ----

    /// 认出了一句话；`named` 是叫了它。
    fn words(&mut self, now: u64, item: Item, named: bool) {
        let late = |round: &Round| round.is_late(&self.voices);
        if self.state() == State::Think && (named || self.round.as_ref().is_some_and(late)) {
            self.void();
        }
        self.spoken_to(now);
        self.join(item);
    }

    /// 规则 2：手上想的作废，要回的仍然算新的。
    fn void(&mut self) {
        let items = self.interrupt().unwrap_or_default().items;
        self.give_back(items);
    }

    /// 规则 5、9：听到了、还没回的话都并进手上的活。
    fn join_heard(&mut self) {
        let heard: Vec<Item> = self.fresh.extract_if(.., |one| one.spoken).collect();
        for one in heard {
            self.join(one);
        }
    }

    /// 规则 5：手上的活不停，把这句话并进去；没有活的算新的。
    fn join(&mut self, item: Item) {
        let Some(round) = self.round.as_mut().filter(|round| round.is_at_work()) else {
            return self.fresh.push(item);
        };
        round.joining.push(item.id);
        self.out.push(Action::Join {
            round: round.id,
            id: item.id,
        });
        round.items.push(item);
    }

    /// 真的有人在说话了：认出了字，或者攒满了。
    fn spoken_to(&mut self, now: u64) {
        match self.state() {
            State::Think if !self.round.as_ref().is_some_and(Round::is_kept) => self.void(),
            State::Listen | State::Think => {}
            // 规则 3：剩下的作废，要回的算回过了。
            State::Speak => {
                self.cut(now);
                self.finish_early();
            }
            // 规则 5：只作废没念的。
            State::Work => self.cut(now),
        }
    }

    /// 规则 3：人声一开始，声音立刻停；快念完的让它念完。
    fn pause(&mut self, now: u64) {
        let reading = self.round.as_mut().and_then(|round| round.reading.as_mut());
        if let Some(reading) = reading.filter(|one| one.sounding && !one.is_nearly_done(now)) {
            reading.sounding = false;
            self.out.push(Action::Hush);
        }
    }

    /// 规则 3：没有人声了、也认完了（并进去的也知道成没成了），接着念：被停下的从头再念一次，再念的又被停下的作废，不然念下一句。
    fn read_on(&mut self, now: u64) {
        let hushed = self.voices.is_empty();
        let ready = |round: &&mut Round| hushed && round.joining.is_empty();
        let Some(round) = self.round.as_mut().filter(ready) else {
            return;
        };
        if round.reading.is_none() {
            round.reading = round.lines.pop_front();
        }
        let Some(reading) = round.reading.as_mut().filter(|one| !one.sounding) else {
            return;
        };
        if reading.times == 2 {
            return self.spoken_to(now);
        }
        reading.times += 1;
        reading.sounding = true;
        reading.ends = None;
        round.answered = true;
        let (round, line) = reading.line;
        self.out.push(Action::Say { round, line });
    }

    /// 没念的都作废，停下的那一句记下念到了哪里；快念完的让它念完。
    fn cut(&mut self, now: u64) {
        let Some(round) = self.round.as_mut() else {
            return;
        };
        round.answered |= !round.lines.is_empty();
        round.lines.clear();
        if let Some(reading) = round.reading.take_if(|one| !one.is_nearly_done(now)) {
            if reading.sounding {
                self.out.push(Action::Hush);
            }
            let (round, line) = reading.line;
            self.out.push(Action::Cut { round, line });
        }
    }

    /// 打断手上这一轮，算回过了；写好的照念（要作废的先 [`Turn::cut`]）。
    fn finish_early(&mut self) {
        if let Some(mut round) = self.interrupt() {
            round.over = true;
            round.answered = true;
            self.round = Some(round);
        }
    }

    /// 打断手上这一轮，交回它；已经结束了的只交回。
    fn interrupt(&mut self) -> Option<Round> {
        let round = self.round.take()?;
        if !round.over {
            self.out.push(Action::Interrupt { round: round.id });
        }
        Some(round)
    }

    // ---- 规则 6：让它停 ----

    fn stop(&mut self, now: u64) {
        if let Some(round) = self.halt(now) {
            self.close(round, true);
        }
        for mut item in std::mem::take(&mut self.fresh) {
            if item.paid.is_some() {
                item.quiet = Quiet::Held;
                self.fresh.push(item);
            } else {
                self.settle(item.id, Outcome::Dropped);
            }
        }
        self.quiet = Some(now + QUIET_MS);
    }

    fn end_quiet(&mut self) {
        self.quiet = None;
        let held = |item: &&mut Item| item.quiet == Quiet::Held;
        for item in self.fresh.iter_mut().filter(held) {
            item.quiet = Quiet::Calls;
        }
    }

    /// 换场景：什么都不留。
    fn leave(&mut self, now: u64) {
        let mut items = self.halt(now).unwrap_or_default().items;
        items.append(&mut self.fresh);
        for item in items {
            self.settle(item.id, Outcome::Dropped);
        }
        self.quiet = None;
    }

    /// 手上的一轮当场停下，快念完的也不等。
    fn halt(&mut self, now: u64) -> Option<Round> {
        self.retry = None;
        self.failed = false;
        if let Some(reading) = self.round.as_mut().and_then(|round| round.reading.as_mut()) {
            reading.ends = None;
        }
        self.cut(now);
        self.interrupt()
    }

    // ---- 规则 7：付费的只有念出名字才算回过 ----

    /// 这一轮要回的都该有结局了，付费的另看念没念到名字。`stopped` 是让它停的。
    fn close(&mut self, round: Round, stopped: bool) {
        let outcome = match (stopped, round.answered) {
            (true, _) => Outcome::Dropped,
            (_, true) => Outcome::Answered,
            _ => Outcome::Silent,
        };
        let mut back = Vec::new();
        for mut item in round.items {
            let names = item.paid.as_deref().unwrap_or_default();
            let read = |name: &String| round.read.iter().any(|text| text.contains(name.as_str()));
            let owed = !names.is_empty() || (stopped && item.paid.is_some());
            if !names.is_empty() && names.iter().all(read) {
                self.settle(item.id, Outcome::Answered);
            } else if !owed {
                self.settle(item.id, outcome);
            } else if item.again == AGAIN_MAX {
                self.settle(item.id, Outcome::Dropped);
            } else {
                item.again += 1;
                back.push(item);
            }
        }
        self.give_back(back);
    }

    // ---- 规则 8：一轮出错 ----

    fn fail(&mut self, now: u64) {
        let failed = self.failed;
        let retry = |round: &mut Round| !failed && !round.answered && round.working.is_none();
        if let Some(round) = self.round.take_if(retry) {
            self.failed = true;
            self.retry = Some(now + RETRY_MS);
            self.give_back(round.items);
        } else if let Some(round) = &mut self.round {
            round.over = true;
            round.answered = true;
        }
    }

    // ---- 规则 9：外面开的一轮 ----

    fn foreign(&mut self, id: u64, item: Item) {
        if item.owner {
            self.end_quiet();
        }
        if self.quiet.is_some() {
            self.out.push(Action::Interrupt { round: id });
            return self.fresh.push(item);
        }
        if self.state() == State::Think {
            self.void();
        }
        let mut round = self.interrupt().unwrap_or_default();
        // 还不知道并进去没有的，再并一次。
        let joining = std::mem::take(&mut round.joining);
        let again = |one: &mut Item| joining.contains(&one.id);
        self.fresh.extend(round.items.extract_if(.., again));
        round.items.push(item);
        self.round = Some(Round {
            id,
            foreign: true,
            working: None,
            over: false,
            ..round
        });
        self.join_heard();
    }
}
