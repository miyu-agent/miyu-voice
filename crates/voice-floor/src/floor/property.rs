//! 性质测试（施工单 LV-3 第六节第 1 条的要求）：随机生成一千份事件序列，人声、文字、后端、播放、控制混在一起，后端和播放
//! 有时不按常理来（不回、晚回、回两次、编号不对、不报播完）。检查：
//!
//! - 任何两次「播这一句」之间、人声结束到「播这一句」之间，都满足间隔表（同一轮里句和句之间除外）：回应说话的人，从人声
//!   结束起不少于 200 毫秒；其余从人声和 AI 的声音里结束得晚的那个起，不少于 1000 毫秒，上一轮说了 15 秒以上时不少于 2000。
//! - 有人在说话、或者上一句还在播时不交「播这一句」。
//! - 每一轮都会收尾（结束或者被打断），不会卡住：离和它有关的最后一个事件不超过 80 秒。
//! - `deadline()` 总是晚于现在。
//! - 每一次因为人声打断（停下、让它播完）的时候，这一次人声区间里攒的人声不少于 800 毫秒（施工 LV-6，默认的
//!   `cut_after`）。人一开口就停下的那一句（施工 LV-62，原因记「开口」）不算在这一条里，另外查：只在开口时停，重播离人声
//!   结束不少于 300 毫秒，同一句因为短的一声只重来一次（留着一轮以后不算）。
//! - 换会话（施工 LV-11，`Switch` 也在随机事件里）：`Switch` 以后、下一个交进来的事件以前，不交「开始一轮」；切换以后开始
//!   的轮不回切换以前交进来的行。
//! - 单位（施工 LV-36）：文字先交来（`Written`、`Follow`），过一会儿报好，有时撤掉、有时报好以后又撤、有时一直不好。检查里
//!   照规则另记一份两类队（`check_units`）：开轮的单位一定是它那一类的队头、报过好、没撤；同一类照交来的先后开、不越过队头；
//!   单位只因为开轮、撤掉、「让它停」、换会话、队满了丢最早的而离开队；跑完以后场控里留着的和另记的一样多（不会因为等久了
//!   悄悄消失）。
//!
//! 听的事件照真的样子来（施工 LV-6）：开口、停顿、接着说、结束都比人声真实的时刻晚到一会儿，带着真实的时刻；人声中间
//! 随机停几下；偶尔带的时刻比到的时刻还晚一点（采样换算的误差，场控要夹住）。

mod check;
mod park;

use std::collections::BTreeMap;

use super::rng::Rng;
use crate::{Action, Event, Floor, FloorConfig, Judged, Kind, Mode, Sentence, To, Written};
use check::{Queues, check, check_onset, check_rounds, check_switch, check_units};
use park::check_parked;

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

    /// 换会话：有时带一个「普通的文字要离 AI 上次说完多久」（施工 LV-17），0 到 60 秒；有时带「一轮最多说多久」（施工 LV-23），
    /// 0 到 12 秒。
    fn switch(&mut self) -> Event {
        let plain_after = self.chance(50).then(|| self.range(0, 60_000));
        let speak_max = self.chance(50).then(|| self.range(0, 12_000));
        Event::Switch {
            plain_after,
            speak_max,
        }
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
                    let quiet = self.voice(at, at + length);
                    voice_free = quiet + 1;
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
                    self.schedule(quiet + delay, judged);
                }
                45..=79 => self.text(at),
                80..=84 => {
                    let on = self.chance(50);
                    self.schedule(at, Event::Address { on });
                }
                85..=86 => {
                    self.schedule(at, Event::Hush);
                }
                87 => {
                    let switch = self.switch();
                    self.schedule(at, switch);
                }
                88..=89 => {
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
                    let event = match self.range(0, 8) {
                        // 不合常理的停顿、接着说（没有开口、停着又停、没停又接着说都可能）。
                        7 => Event::Pause {
                            at: at.saturating_sub(self.range(0, 500)),
                        },
                        8 => Event::Resume {
                            at: at.saturating_sub(self.range(0, 500)),
                        },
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

    /// 一条文字或者一个后续（施工 LV-36），连同宿主那一头怎么对待它。
    fn text(&mut self, at: u64) {
        let kind = match self.range(0, 10) {
            0..=5 => Kind::Plain,
            6..=7 => Kind::Named,
            // 施工 LV-43：主人的单位（宿主照后续建；这里文字、后续两种都造，场控一样对待）。
            10 => Kind::Owner,
            _ => Kind::Paid {
                words: vec!["阿青".to_string()],
            },
        };
        // 施工 LV-36：有时是宿主建的后续。
        let follow = self.chance(15);
        let id = if follow {
            format!("f{at}")
        } else {
            format!("w{at}")
        };
        let event = if follow {
            Event::Follow {
                id: id.clone(),
                kind,
            }
        } else {
            Event::Written(Written {
                id: id.clone(),
                from: "观众".to_string(),
                text: "随便说点什么".to_string(),
                kind,
            })
        };
        self.schedule(at, event);
        self.settle(at, &id);
    }

    /// 宿主那一头怎么对待一个单位（施工 LV-36）：多半过一会儿报好；有时撤掉；有时报好以后又撤（可能已经开了轮）；偶尔
    /// 一直不好（挡着同一类后面的，直到「让它停」、换会话）。
    fn settle(&mut self, at: u64, id: &str) {
        let ready = Event::Ready { id: id.to_string() };
        let withdraw = Event::Withdraw { id: id.to_string() };
        match self.range(0, 99) {
            0..=79 => {
                let when = at + self.range(0, 6_000);
                self.schedule(when, ready);
            }
            80..=91 => {
                let when = at + self.range(0, 6_000);
                self.schedule(when, withdraw);
            }
            92..=97 => {
                let when = at + self.range(0, 3_000);
                self.schedule(when, ready);
                let later = when + self.range(0, 6_000);
                self.schedule(later, withdraw);
            }
            _ => {}
        }
    }

    /// 一段人声，真实的起止是 `start`、`end`：开口晚到 0～400 毫秒，中间随机停几下（停顿晚到 150～300、接着说晚到
    /// 250～400），结束晚到 0～800；偶尔开口带的时刻比到的时刻晚一点。交回结束到的时刻。
    fn voice(&mut self, start: u64, end: u64) -> u64 {
        let told = start + self.range(0, 400);
        let onset = if self.chance(5) {
            told + self.range(1, 30)
        } else {
            start
        };
        self.schedule(told, Event::Onset { at: onset });
        let mut arrived = told;
        let mut from = start;
        while self.chance(40) {
            let stop = from + self.range(100, 3_000);
            let back = stop + self.range(100, 1_500);
            if back + 100 >= end {
                break;
            }
            let paused = (stop + self.range(150, 300)).max(arrived);
            let resumed = (back + self.range(250, 400)).max(paused);
            self.schedule(paused, Event::Pause { at: stop });
            self.schedule(resumed, Event::Resume { at: back });
            (arrived, from) = (resumed, back);
        }
        let quiet = (end + self.range(0, 800)).max(arrived);
        self.schedule(quiet, Event::Quiet { at: end });
        quiet
    }

    /// 推到 `until`。
    fn run(&mut self, until: u64) {
        loop {
            let next_event = self.scheduled.keys().next().map(|(at, _)| *at);
            let next_tick = self.floor.deadline();
            // 同一刻到点的先交「到点了」：场控本来就先处理到了时候的事、再处理事件（`handle` 里先推一步），这样记录里的先后
            // 和场控做的先后一致，检查才不会把「到点播的一句」算到同一刻来的开口后面（施工 LV-6 量出来的，seed 30）。
            let (at, event) = match (next_event, next_tick) {
                (Some(event), tick) if event <= until && tick.is_none_or(|tick| event < tick) => {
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
            // 停下但留着（施工 LV-47）：嘴停了，引擎不回报。
            Action::Hold { .. } => {
                if let Some((_, _, Some(key))) = self.playing.take() {
                    self.scheduled.remove(&key);
                }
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
        if self.chance(20) {
            // 主人直接说的轮（施工 LV-23）：不受一轮最多说多久的闸管。
            keys.push(self.schedule(when, Event::Direct { round }));
        }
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

#[test]
fn a_thousand_random_sequences_never_break_the_gap_table_or_get_stuck() {
    let mut plays = 0;
    let mut cross_round = 0;
    let mut switches = 0;
    let mut capped = 0;
    let mut units = 0;
    let mut withdrawn = 0;
    let mut parks = 0;
    let mut onset_holds = 0;
    for seed in 0..1_000 {
        let mut world = World::new(seed);
        world.script(300_000);
        world.run(900_000);
        let problems = check(&world.record);
        assert!(problems.is_empty(), "seed {seed}: {problems:?}");
        let problems = check_rounds(&world.record, 800_000);
        assert!(problems.is_empty(), "seed {seed}: {problems:?}");
        let problems = check_switch(&world.record);
        assert!(problems.is_empty(), "seed {seed}: {problems:?}");
        let problems = check_onset(&world.record);
        assert!(problems.is_empty(), "seed {seed}: {problems:?}");
        let problems = check_parked(&world.record, 800_000);
        assert!(problems.is_empty(), "seed {seed}: {problems:?}");
        parks += world
            .record
            .iter()
            .filter(|(_, item)| matches!(item, Item::Out(Action::Park { .. })))
            .count();
        onset_holds += world
            .record
            .iter()
            .filter(|(_, item)| {
                matches!(item, Item::Out(Action::Log(note))
                    if note.why == crate::Why::Onset && matches!(note.what, crate::What::Hold(_)))
            })
            .count();
        let mut queues = Queues::default();
        let problems = check_units(&world.record, &mut queues);
        assert!(problems.is_empty(), "seed {seed}: {problems:?}");
        let held = world.floor.held();
        assert_eq!(
            (held.paid, held.texts, held.owners),
            queues.lengths(),
            "seed {seed}: 场控里留着的单位和照规则另记的不一样多"
        );
        units += queues.started;
        withdrawn += queues.withdrawn;
        switches += world
            .record
            .iter()
            .filter(|(_, item)| matches!(item, Item::In(Event::Switch { .. })))
            .count();
        capped += world
            .record
            .iter()
            .filter(|(_, item)| matches!(item, Item::Out(Action::Capped { .. })))
            .count();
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
    assert!(switches > 1_000, "switches {switches}");
    assert!(capped > 100, "capped {capped}");
    // 施工 LV-36：单位真的开了很多轮、真的撤了很多个。
    assert!(units > 10_000, "units {units}");
    assert!(withdrawn > 1_000, "withdrawn {withdrawn}");
    // 施工 LV-47：真的有很多轮被人声打断、留着。
    assert!(parks > 1_000, "parks {parks}");
    // 施工 LV-62：真的有很多句在人开口时停下。
    assert!(onset_holds > 1_000, "onset holds {onset_holds}");
}
