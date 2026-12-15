//! 性质测试（施工单 LV-3 第六节第 1 条的要求）：随机生成一千份事件序列，人声、文字、后端、播放、控制混在一起，后端和播放
//! 有时不按常理来（不回、晚回、回两次、编号不对、不报播完）。检查：
//!
//! - 任何两次「播这一句」之间、人声结束到「播这一句」之间，都满足间隔表（同一轮里句和句之间除外）：回应说话的人，从人声
//!   结束起不少于 200 毫秒；其余从人声和 AI 的声音里结束得晚的那个起，不少于 1000 毫秒，上一轮说了 15 秒以上时不少于 2000。
//! - 有人在说话、或者上一句还在播时不交「播这一句」。
//! - 每一轮都会收尾（结束或者被打断），不会卡住：离和它有关的最后一个事件不超过 80 秒。
//! - `deadline()` 总是晚于现在。

use std::collections::BTreeMap;

use super::rng::Rng;
use crate::{
    Action, Event, Floor, FloorConfig, Judged, Kind, Mode, Reason, Sentence, To, What, Written,
};

/// 排着的事件的位置：时间和先后。
type Key = (u64, u64);

/// 随机的世界：人、文字参与者、控制按随机的时间来；后端、播放照动作回应，有时不按常理。
struct World {
    floor: Floor,
    rng: Rng,
    scheduled: BTreeMap<(u64, u64), Event>,
    seq: u64,
    durations: BTreeMap<u64, u64>,
    next_sentence: u64,
    /// 正在播的那一句：编号、开始的时间、「播完了」排在哪里。
    playing: Option<(u64, u64, Option<Key>)>,
    /// 每一轮还没发出去的后端事件排在哪里。
    round_keys: BTreeMap<u64, Vec<(u64, u64)>>,
    record: Vec<(u64, Item)>,
}

#[derive(Debug, Clone)]
enum Item {
    In(Event),
    Out(Action),
}

impl World {
    fn new(seed: u64) -> World {
        World {
            floor: Floor::new(FloorConfig::default(), seed),
            rng: Rng::new(seed ^ 0x5EED),
            scheduled: BTreeMap::new(),
            seq: 0,
            durations: BTreeMap::new(),
            next_sentence: 1,
            playing: None,
            round_keys: BTreeMap::new(),
            record: Vec::new(),
        }
    }

    fn range(&mut self, low: u64, high: u64) -> u64 {
        self.rng.within(crate::Span {
            min: low,
            max: high,
        })
    }

    fn chance(&mut self, percent: u64) -> bool {
        self.range(0, 99) < percent
    }

    fn schedule(&mut self, at: u64, event: Event) -> (u64, u64) {
        self.seq += 1;
        self.scheduled.insert((at, self.seq), event);
        (at, self.seq)
    }

    /// 写好剧本：人、文字参与者、控制，到 `end` 为止。
    fn script(&mut self, end: u64) {
        let mut at = 0;
        let mut voice_free = 0;
        let mut line = 0;
        while at < end {
            at += self.range(0, 4_000);
            match self.range(0, 99) {
                0..=44 => {
                    if at < voice_free {
                        continue;
                    }
                    let length = self.range(100, 12_000);
                    self.schedule(at, Event::Onset);
                    self.schedule(at + length, Event::Quiet);
                    voice_free = at + length + 1;
                    line += 1;
                    let to = match self.range(0, 9) {
                        0..=3 => To::Ai,
                        4..=6 => To::Unsure,
                        7 => To::Other,
                        _ => To::Post {
                            id: "p".to_string(),
                            from: "观众".to_string(),
                        },
                    };
                    let delay = self.range(0, 800);
                    let judged = Event::Judged(Judged {
                        speaker: "甲".to_string(),
                        to,
                        line: format!("l{line}"),
                        end: at + length,
                    });
                    self.schedule(at + length + delay, judged);
                }
                45..=79 => {
                    let kind = match self.range(0, 9) {
                        0..=5 => Kind::Plain,
                        6..=7 => Kind::Named,
                        _ => Kind::Paid {
                            words: vec!["阿青".to_string()],
                        },
                    };
                    let written = Written {
                        id: format!("w{at}"),
                        from: "观众".to_string(),
                        text: "随便说点什么".to_string(),
                        kind,
                    };
                    self.schedule(at, Event::Written(written));
                }
                80..=84 => {
                    let on = self.chance(50);
                    self.schedule(at, Event::Address { on });
                }
                85..=86 => {
                    self.schedule(at, Event::Hush);
                }
                87..=89 => {
                    let mode = if self.chance(50) {
                        Mode::Active
                    } else {
                        Mode::Cautious
                    };
                    self.schedule(at, Event::Mode(mode));
                }
                _ => {
                    // 不合常理的后端、播放事件。
                    let round = self.range(0, 6);
                    let id = self.range(0, 30);
                    let event = match self.range(0, 6) {
                        0 => Event::RoundStarted { round },
                        // 编号和后端真出的句子不重（检查时按编号找它属于哪一轮）。
                        1 => Event::Sentence(Sentence {
                            round,
                            id: 1_000_000 + at,
                            text: "乱入".to_string(),
                            duration: 800,
                        }),
                        2 => Event::ToolStarted { round },
                        3 => Event::ToolReturned { round },
                        4 => Event::RoundEnded { round },
                        5 => Event::PlayEnded { id },
                        _ => Event::PlayStopped { id, played: 10 },
                    };
                    self.schedule(at, event);
                }
            }
        }
    }

    /// 推到 `until`。
    fn run(&mut self, until: u64) {
        loop {
            let next_event = self.scheduled.keys().next().map(|(at, _)| *at);
            let next_tick = self.floor.deadline();
            let (at, event) = match (next_event, next_tick) {
                (Some(event), tick) if event <= until && tick.is_none_or(|tick| event <= tick) => {
                    let Some(((at, _), event)) = self.scheduled.pop_first() else {
                        break;
                    };
                    (at, event)
                }
                (_, Some(tick)) if tick <= until => (tick, Event::Tick),
                _ => break,
            };
            self.handle(at, event);
            if let Some(due) = self.floor.deadline() {
                assert!(due > at, "deadline {due} is not after {at}");
            }
        }
    }

    fn handle(&mut self, at: u64, event: Event) {
        if let Event::Sentence(sentence) = &event {
            self.durations
                .entry(sentence.id)
                .or_insert(sentence.duration);
        }
        if let Event::PlayEnded { id } | Event::PlayStopped { id, .. } = &event
            && self.playing.is_some_and(|(playing, _, _)| playing == *id)
        {
            self.playing = None;
        }
        self.record.push((at, Item::In(event.clone())));
        for action in self.floor.handle(at, event) {
            self.react(at, &action);
            self.record.push((at, Item::Out(action)));
        }
    }

    fn react(&mut self, at: u64, action: &Action) {
        match action {
            Action::Play { id } => {
                let duration = self.durations.get(id).copied().unwrap_or(1_000);
                if self.chance(95) {
                    let delay = self.range(0, 100);
                    self.schedule(at + delay, Event::PlayStarted { id: *id });
                }
                let key = if self.chance(92) {
                    let key = self.schedule(at + duration, Event::PlayEnded { id: *id });
                    if self.chance(5) {
                        self.schedule(at + duration + 50, Event::PlayEnded { id: *id });
                    }
                    Some(key)
                } else {
                    None
                };
                self.playing = Some((*id, at, key));
            }
            Action::Stop => {
                if let Some((id, started, key)) = self.playing.take() {
                    if let Some(key) = key {
                        self.scheduled.remove(&key);
                    }
                    self.schedule(
                        at,
                        Event::PlayStopped {
                            id,
                            played: at - started,
                        },
                    );
                }
            }
            Action::Start(start) => self.answer(at, start.round),
            Action::Interrupt { round, .. } if self.chance(50) => {
                for key in self.round_keys.remove(round).unwrap_or_default() {
                    self.scheduled.remove(&key);
                }
            }
            _ => {}
        }
    }

    /// 后端回应一轮：有时不回、晚回，出 0 到 4 句，有时用工具，有时不报结束，有时同一句交两次。
    fn answer(&mut self, at: u64, round: u64) {
        if self.chance(8) {
            return;
        }
        let mut keys = Vec::new();
        let mut when = at + self.range(0, 500);
        keys.push(self.schedule(when, Event::RoundStarted { round }));
        when += self.range(200, 3_000);
        let count = self.range(0, 4);
        let tool_after = if self.chance(25) {
            self.range(0, count)
        } else {
            u64::MAX
        };
        for index in 0..count {
            if index == tool_after {
                keys.push(self.schedule(when, Event::ToolStarted { round }));
                when += self.range(1_000, 15_000);
                keys.push(self.schedule(when, Event::ToolReturned { round }));
            }
            let id = self.next_sentence;
            self.next_sentence += 1;
            let duration = self.range(300, 6_000);
            let sentence = Sentence {
                round,
                id,
                text: format!("第{id}句"),
                duration,
            };
            keys.push(self.schedule(when, Event::Sentence(sentence.clone())));
            if self.chance(5) {
                keys.push(self.schedule(when + 10, Event::Sentence(sentence)));
            }
            when += self.range(0, 1_500);
        }
        if self.chance(92) {
            keys.push(self.schedule(when + 1, Event::RoundEnded { round }));
        }
        self.round_keys.insert(round, keys);
    }
}

/// 按事件和动作的记录核对间隔表和不插话；交回违反的地方。
fn check(record: &[(u64, Item)]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut voice = false;
    let mut voice_end: Option<u64> = None;
    let mut sentence_round: BTreeMap<u64, u64> = BTreeMap::new();
    let mut to_person: BTreeMap<u64, bool> = BTreeMap::new();
    let mut spoken: BTreeMap<u64, u64> = BTreeMap::new();
    // 正在播：编号、轮、开始的时间。
    let mut playing: Option<(u64, u64, u64)> = None;
    // AI 上一个声音结束：时间、轮。
    let mut ai_end: Option<(u64, u64)> = None;
    for (at, item) in record {
        let at = *at;
        match item {
            Item::In(Event::Onset) => voice = true,
            Item::In(Event::Quiet) => {
                voice = false;
                voice_end = Some(at);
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
                to_person.insert(start.round, start.reason == Reason::Addressed);
                // 由文字引起的轮（含补上名字的）要等人声静够 1500 毫秒。
                let by_text = matches!(
                    start.reason,
                    Reason::Paid | Reason::Named | Reason::Plain | Reason::Thanks
                );
                if by_text
                    && let Some(end) = voice_end
                    && at < end + 1_500
                {
                    problems.push(format!(
                        "{at}: {:?} round only {} ms after a voice",
                        start.reason,
                        at - end
                    ));
                }
            }
            Item::Out(Action::Merge { round, .. }) => {
                to_person.insert(*round, true);
            }
            Item::Out(Action::Stop) => end_playing(&mut playing, at, &mut ai_end, &mut spoken),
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
fn check_rounds(record: &[(u64, Item)], before: u64) -> Vec<String> {
    let mut problems = Vec::new();
    let mut sentence_round: BTreeMap<u64, u64> = BTreeMap::new();
    let mut last: BTreeMap<u64, u64> = BTreeMap::new();
    let mut closed: BTreeMap<u64, u64> = BTreeMap::new();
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
            Item::Out(Action::Interrupt { round, .. }) => {
                closed.entry(*round).or_insert(*at);
                None
            }
            Item::Out(Action::Log(note)) => {
                if let What::Finish(round) = note.what {
                    closed.entry(round).or_insert(*at);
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

#[test]
fn a_thousand_random_sequences_never_break_the_gap_table_or_get_stuck() {
    let mut plays = 0;
    let mut cross_round = 0;
    for seed in 0..1_000 {
        let mut world = World::new(seed);
        world.script(300_000);
        world.run(900_000);
        let problems = check(&world.record);
        assert!(problems.is_empty(), "seed {seed}: {problems:?}");
        let problems = check_rounds(&world.record, 800_000);
        assert!(problems.is_empty(), "seed {seed}: {problems:?}");
        plays += world
            .record
            .iter()
            .filter(|(_, item)| matches!(item, Item::Out(Action::Play { .. })))
            .count();
        cross_round += world
            .record
            .iter()
            .filter(|(_, item)| matches!(item, Item::Out(Action::Start(_))))
            .count();
    }
    // 序列要真的用上了这些规则：播了很多句、开始了很多轮。
    assert!(plays > 10_000, "plays {plays}");
    assert!(cross_round > 10_000, "rounds {cross_round}");
}
