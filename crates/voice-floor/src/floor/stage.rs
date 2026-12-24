//! 测试用的舞台：照剧本推演场控。到了 `deadline()` 就交「到点了」；可以让播放、回答的后端自动扮演：
//! 播放收到「播这一句」立刻报开始播，过了这一句的时长报播完，收到「停下」报被停下；后端收到「开始一轮」立刻报开始，
//! 过 `first` 毫秒出第一句，以后每隔 `every` 毫秒出一句，一共 `count` 句，最后一句以后报结束；收到「打断这一轮」就不再出。

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    Action, Event, Floor, FloorConfig, Judged, Kind, Note, Sentence, Start, To, What, Written,
};

/// 自动扮演的后端。
#[derive(Debug, Clone)]
pub(crate) struct Backend {
    pub(crate) first: u64,
    pub(crate) every: u64,
    pub(crate) length: u64,
    pub(crate) count: u64,
    /// 每一句的文字，按句子的编号（从 1 起，跨轮连着数）取；不够的写「第几句」。
    pub(crate) texts: Vec<String>,
}

pub(crate) struct Stage {
    pub(crate) floor: Floor,
    pub(crate) actions: Vec<(u64, Action)>,
    pub(crate) events: Vec<(u64, Event)>,
    scheduled: BTreeMap<(u64, u64), Event>,
    seq: u64,
    durations: BTreeMap<u64, u64>,
    player: bool,
    backend: Option<Backend>,
    next_sentence: u64,
    /// 正在播的那一句：编号、开始的时间、「播完了」排在哪里。
    playing: Option<(u64, u64, (u64, u64))>,
    /// 每一轮自动出的事件排在哪里（打断时撤掉）。
    round_keys: BTreeMap<u64, Vec<(u64, u64)>>,
    /// 宿主自动扮演（施工 LV-70）：这几条场控一请就报好（[`Stage::post`] 交来的）。
    prompt: BTreeSet<String>,
}

impl Stage {
    /// 默认的配置，只有「普通的文字先让主播一步」是 0（施工 LV-70 加的，默认 4 秒）：别的规则的测试照原来的时刻看。让多久、
    /// 收回、过期用默认的配置测（`ask/tests.rs`、性质测试）。
    pub(crate) fn new(seed: u64) -> Stage {
        let config = FloorConfig {
            give_way: 0,
            ..FloorConfig::default()
        };
        Stage::with(config, seed)
    }

    pub(crate) fn with(config: FloorConfig, seed: u64) -> Stage {
        Stage {
            floor: Floor::new(config, seed),
            actions: Vec::new(),
            events: Vec::new(),
            scheduled: BTreeMap::new(),
            seq: 0,
            durations: BTreeMap::new(),
            player: false,
            backend: None,
            next_sentence: 1,
            playing: None,
            round_keys: BTreeMap::new(),
            prompt: BTreeSet::new(),
        }
    }

    /// 播放自动扮演。
    pub(crate) fn player(mut self) -> Stage {
        self.player = true;
        self
    }

    /// 后端自动扮演：`first` 毫秒后出第一句，每句 `length` 毫秒长，隔 200 毫秒出下一句，一共 `count` 句。
    pub(crate) fn backend(mut self, first: u64, length: u64, count: u64) -> Stage {
        self.backend = Some(Backend {
            first,
            every: 200,
            length,
            count,
            texts: Vec::new(),
        });
        self
    }

    /// 后端自动出的句子的文字。
    pub(crate) fn texts(mut self, texts: &[&str]) -> Stage {
        if let Some(backend) = self.backend.as_mut() {
            backend.texts = texts.iter().map(|text| (*text).to_string()).collect();
        }
        self
    }

    /// 在 `at` 交一个事件（先把 `at` 以前该发生的都推完）。
    pub(crate) fn at(&mut self, at: u64, event: Event) {
        self.schedule(at, event);
        self.until(at);
    }

    /// 在 `at` 交一条文字，场控一请宿主写就报好（施工 LV-70；原来是一交来就报好）；主人的不用请，当场报好。`event` 是
    /// [`written`]、[`paid`] 造的。
    pub(crate) fn post(&mut self, at: u64, event: Event) {
        self.plan_post(at, event);
        self.until(at);
    }

    /// 同 [`Stage::post`]，先排着，不往前推。
    pub(crate) fn plan_post(&mut self, at: u64, event: Event) {
        let mut owner = None;
        if let Event::Written(written) = &event {
            if written.kind == Kind::Owner {
                owner = Some(written.id.clone());
            } else {
                self.prompt.insert(written.id.clone());
            }
        }
        self.schedule(at, event);
        if let Some(id) = owner {
            self.schedule(at, ready(&id));
        }
    }

    /// 在 `at` 交一个事件，先排着，不往前推（推的时候按时间先后交）。
    pub(crate) fn plan(&mut self, at: u64, event: Event) {
        self.schedule(at, event);
    }

    /// 推到 `until`：排着的事件和到点了按时间先后交，同一时刻事件在前。
    pub(crate) fn until(&mut self, until: u64) {
        loop {
            let next_event = self.scheduled.keys().next().map(|(at, _)| *at);
            let next_tick = self.floor.deadline();
            match (next_event, next_tick) {
                (Some(event), tick) if event <= until && tick.is_none_or(|tick| event <= tick) => {
                    let Some((key, event)) = self.scheduled.pop_first() else {
                        break;
                    };
                    self.handle(key.0, event);
                }
                (_, Some(tick)) if tick <= until => self.handle(tick, Event::Tick),
                _ => break,
            }
        }
    }

    fn schedule(&mut self, at: u64, event: Event) -> (u64, u64) {
        self.seq += 1;
        let key = (at, self.seq);
        self.scheduled.insert(key, event);
        key
    }

    fn handle(&mut self, at: u64, event: Event) {
        if let Event::Sentence(sentence) = &event {
            self.durations.insert(sentence.id, sentence.duration);
        }
        if let Event::PlayEnded { id } | Event::PlayStopped { id, .. } = &event
            && self.playing.is_some_and(|(playing, _, _)| playing == *id)
        {
            self.playing = None;
        }
        self.events.push((at, event.clone()));
        for action in self.floor.handle(at, event) {
            self.react(at, &action);
            self.actions.push((at, action));
        }
    }

    fn react(&mut self, at: u64, action: &Action) {
        match action {
            Action::Play { id } if self.player => {
                let duration = self.durations.get(id).copied().unwrap_or(1_000);
                self.schedule(at, Event::PlayStarted { id: *id });
                let key = self.schedule(at + duration, Event::PlayEnded { id: *id });
                self.playing = Some((*id, at, key));
            }
            Action::Stop if self.player => {
                if let Some((id, started, key)) = self.playing.take() {
                    self.scheduled.remove(&key);
                    let played = at - started;
                    self.schedule(at, Event::PlayStopped { id, played });
                }
            }
            // 停下但留着（施工 LV-47）：嘴停了，引擎不回报「停了」（场控自己已经收拾好）。
            Action::Hold { .. } if self.player => {
                if let Some((_, _, key)) = self.playing.take() {
                    self.scheduled.remove(&key);
                }
            }
            Action::Invite { ids } => {
                if ids.iter().all(|id| self.prompt.contains(id)) {
                    self.schedule(at, ready(&ids[0]));
                }
            }
            Action::Start(start) => self.answer(at, start),
            Action::Interrupt { round, .. } => {
                for key in self.round_keys.remove(round).unwrap_or_default() {
                    self.scheduled.remove(&key);
                }
            }
            _ => {}
        }
    }

    fn answer(&mut self, at: u64, start: &Start) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let round = start.round;
        let mut keys = vec![self.schedule(at, Event::RoundStarted { round })];
        for index in 0..backend.count {
            let id = self.next_sentence;
            self.next_sentence += 1;
            let text = usize::try_from(id - 1)
                .ok()
                .and_then(|index| backend.texts.get(index).cloned())
                .unwrap_or_else(|| format!("第{id}句"));
            let sentence = Sentence {
                round,
                id,
                text,
                duration: backend.length,
            };
            let when = at + backend.first + index * backend.every;
            keys.push(self.schedule(when, Event::Sentence(sentence)));
        }
        let last = at + backend.first + backend.count.saturating_sub(1) * backend.every + 1;
        keys.push(self.schedule(last, Event::RoundEnded { round }));
        self.round_keys.insert(round, keys);
    }

    /// 所有「播这一句」：时间和编号。
    pub(crate) fn plays(&self) -> Vec<(u64, u64)> {
        self.actions
            .iter()
            .filter_map(|(at, action)| match action {
                Action::Play { id } => Some((*at, *id)),
                _ => None,
            })
            .collect()
    }

    /// 所有「开始一轮」。
    pub(crate) fn starts(&self) -> Vec<(u64, Start)> {
        self.actions
            .iter()
            .filter_map(|(at, action)| match action {
                Action::Start(start) => Some((*at, start.clone())),
                _ => None,
            })
            .collect()
    }

    /// 所有满足条件的动作。
    pub(crate) fn find(&self, pick: impl Fn(&Action) -> bool) -> Vec<(u64, Action)> {
        self.actions
            .iter()
            .filter(|(_, action)| pick(action))
            .cloned()
            .collect()
    }

    /// 所有记的笔。
    pub(crate) fn notes(&self) -> Vec<(u64, Note)> {
        self.actions
            .iter()
            .filter_map(|(at, action)| match action {
                Action::Log(note) => Some((*at, *note)),
                _ => None,
            })
            .collect()
    }

    /// 某一种「做了什么」记过没有。
    pub(crate) fn noted(&self, what: What) -> bool {
        self.notes().iter().any(|(_, note)| note.what == what)
    }
}

/// 一句对 AI 说的话判断完了。
pub(crate) fn to_ai(line: &str, end: u64) -> Event {
    judged(line, To::Ai, end)
}

/// 一句话判断完了。
pub(crate) fn judged(line: &str, to: To, end: u64) -> Event {
    Event::Judged(Judged {
        speaker: "甲".to_string(),
        to,
        line: line.to_string(),
        end,
    })
}

/// 文字参与者来了一条。
pub(crate) fn written(id: &str, kind: Kind) -> Event {
    Event::Written(Written {
        id: id.to_string(),
        from: "观众".to_string(),
        text: "随便说点什么".to_string(),
        kind,
    })
}

/// 宿主报这个单位好了（施工 LV-36）。
pub(crate) fn ready(id: &str) -> Event {
    Event::Ready { id: id.to_string() }
}

/// 宿主撤掉这个单位（施工 LV-36）。
pub(crate) fn withdraw(id: &str) -> Event {
    Event::Withdraw { id: id.to_string() }
}

/// 宿主建一个后续（施工 LV-36）。
pub(crate) fn follow(id: &str, kind: Kind) -> Event {
    Event::Follow {
        id: id.to_string(),
        kind,
    }
}

/// 付费的文字，必须说到 `words`。
pub(crate) fn paid(id: &str, words: &[&str]) -> Event {
    written(
        id,
        Kind::Paid {
            words: words.iter().map(|word| (*word).to_string()).collect(),
        },
    )
}

/// 后端出了一句。
pub(crate) fn sentence(round: u64, id: u64, duration: u64) -> Event {
    Event::Sentence(Sentence {
        round,
        id,
        text: format!("第{id}句"),
        duration,
    })
}
