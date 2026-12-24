//! 性质测试的随机世界（从 `property.rs` 拆出来，施工 LV-70）：人、文字参与者、控制按随机的时间来；宿主、后端、播放照动作回应，
//! 有时不按常理。

use std::collections::BTreeMap;

use super::super::rng::Rng;
use crate::{Action, Event, Floor, FloorConfig, Judged, Kind, Mode, Sentence, To, Took, Written};

/// 排着的事件的位置：时间和先后。
type Key = (u64, u64);

/// 随机的世界：人、文字参与者、控制按随机的时间来；后端、播放照动作回应，有时不按常理。
pub(super) struct World {
    calm: bool,
    pub(super) floor: Floor,
    rng: Rng,
    scheduled: BTreeMap<(u64, u64), Event>,
    seq: u64,
    durations: BTreeMap<u64, u64>,
    next_sentence: u64,
    /// 正在播的那一句：编号、开始的时间、「播完了」排在哪里。
    playing: Option<(u64, u64, Option<Key>)>,
    /// 每一轮还没发出去的后端事件排在哪里。
    round_keys: BTreeMap<u64, Vec<(u64, u64)>>,
    pub(super) record: Vec<(u64, Item)>,
}

/// 记下的一件：交进去的事件，交出来的动作。
#[derive(Debug, Clone)]
pub(super) enum Item {
    In(Event),
    Out(Action),
}

impl World {
    /// `calm`：事情疏一些，文字多半是普通的（施工 LV-70）。
    pub(super) fn new(seed: u64, calm: bool) -> World {
        World {
            calm,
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
    pub(super) fn script(&mut self, end: u64) {
        let mut at = 0;
        let mut voice_free = 0;
        let mut line = 0;
        while at < end {
            at += self.range(0, if self.calm { 15_000 } else { 4_000 });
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
                    // 认字多半很快，有时要几秒（施工 LV-70：请普通的以前要等它）。
                    let delay = if self.chance(80) {
                        self.range(0, 800)
                    } else {
                        self.range(800, 5_000)
                    };
                    let judged = |to: To, line: String, end: u64| {
                        Event::Judged(Judged {
                            speaker: "甲".to_string(),
                            to,
                            line,
                            end,
                        })
                    };
                    // 施工 LV-76：有时切成两段认，头一段人还在说的时候就认出来了；有时没有字，一直没有判断。
                    if self.chance(20) {
                        let end = at + length / 2;
                        let when = end + self.range(200, 1_500);
                        let to = if self.chance(20) { To::Ai } else { To::Unsure };
                        self.schedule(when, judged(to, format!("l{line}a"), end));
                    }
                    if self.chance(80) {
                        let last = judged(to, format!("l{line}"), at + length);
                        self.schedule(quiet + delay, last);
                    }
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

    /// 一条文字或者一个后续（施工 LV-36）。后续、主人的，宿主马上写；别的等场控请了才写（施工 LV-70，见 [`World::react`]）。
    fn text(&mut self, at: u64) {
        let kind = match self.range(0, 10) {
            0..=5 => Kind::Plain,
            6..=9 if self.calm && self.chance(80) => Kind::Plain,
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
        let at_once = follow || kind == Kind::Owner;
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
        if at_once {
            self.settle(at, &id);
        }
    }

    /// 宿主那一头怎么对待一个单位（施工 LV-36）：多半过一会儿报好；有时撤掉；有时报好以后又撤（可能已经开了轮）；偶尔
    /// 很久都没好，到了宿主自己的上限才撤（施工 LV-70：原来是一直不好；真的宿主 60 秒没动静就收住，一次只写一条以后它挡着所有
    /// 文字）。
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
            _ => {
                self.schedule(at + 60_000, withdraw);
            }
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
    pub(super) fn run(&mut self, until: u64) {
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
            Action::Invite { ids } => self.settle(at, &ids[0]),
            Action::Start(start) => self.answer(at, start.round),
            // 施工 LV-83：后端说那一句怎么接，照先后；并进去的过一会儿说以前写的还要不要。两样都有时不说。
            Action::Merge { round, quiet, .. } if self.chance(96) => {
                let round = *round;
                let how = match self.range(0, 99) {
                    0..=39 => Took::In,
                    40..=89 if *quiet => Took::Restart,
                    _ => Took::Later,
                };
                self.schedule(at + 7, Event::Took { round, how });
                if *quiet && how == Took::In && self.chance(85) {
                    let keep = self.chance(40);
                    let when = at + 7 + self.range(0, 9_000);
                    self.schedule(when, Event::Revise { round, keep });
                }
            }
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
