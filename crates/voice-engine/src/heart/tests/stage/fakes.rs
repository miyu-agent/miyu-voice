//! 舞台上的几样假东西和它们共用的账。

use voice_turn::Outcome;

use super::Shared;
use crate::{Brain, Clip, EngineConfig, Entry, Heard, Line, Log, Mouth, Played, Speakable};

/// 账上的一笔。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Call {
    Recognize(u64),
    Record(Line),
    Open {
        round: u64,
        items: Vec<u64>,
        owner: bool,
        names: Vec<String>,
        unheard: Vec<u64>,
    },
    Interrupt(u64),
    Join(u64, u64),
    Settle(u64, Outcome),
    Cut {
        round: u64,
        heard: Option<Heard>,
        unsaid: Vec<String>,
        lost: Vec<String>,
    },
    Synthesize(String),
    Forget(u64),
    /// 交给嘴的是哪一句的声音。
    Play(String),
    Stop,
}

impl Call {
    /// 没念的：有人说话才没念的，和念不出来的。
    pub(super) fn unread(self) -> Option<(Vec<String>, Vec<String>)> {
        match self {
            Call::Cut { unsaid, lost, .. } => Some((unsaid, lost)),
            _ => None,
        }
    }
}

/// 嘴怎么播一段。
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Plays {
    /// 播到完。
    Through,
    /// 播到一半出错。
    Breaks,
    /// 播完了不报。
    Forgets,
}

/// 默认的「念得出来」：原样念。
pub(crate) fn plain() -> Speakable {
    Box::new(|text: &str| Some(text.to_string()))
}

/// 配置里 AI 的名字是「小满」。
pub(crate) fn named_config() -> EngineConfig {
    EngineConfig {
        names: vec!["小满".to_string()],
        ..EngineConfig::default()
    }
}

/// 几样假东西共用的：账、现在几点、内容编到几号、嘴正在播的从什么时候开始、播多久、头脑收不收。
#[derive(Clone, Default)]
pub(crate) struct Book {
    pub(super) calls: Shared<Vec<(u64, Call)>>,
    pub(super) clock: Shared<u64>,
    pub(super) ids: Shared<u64>,
    pub(super) sounding: Shared<Option<(u64, u64)>>,
    pub(super) refuses: Shared<bool>,
    /// 主人的名单；没有的是主人私聊。
    pub(super) owners: Shared<Option<Vec<String>>>,
}

impl Book {
    pub(super) fn add(&self, call: Call) {
        let now = *self.clock.lock().unwrap();
        self.calls.lock().unwrap().push((now, call));
    }

    pub(crate) fn id(&self) -> u64 {
        let mut ids = self.ids.lock().unwrap();
        *ids += 1;
        *ids
    }
}

pub(super) struct FakeBrain(pub(super) Book);

impl Brain for FakeBrain {
    fn record(&mut self, line: &Line) -> u64 {
        self.0.add(Call::Record(line.clone()));
        self.0.id()
    }

    fn open(
        &mut self,
        round: u64,
        items: &[u64],
        owner: bool,
        names: &[String],
        unheard: &[u64],
    ) -> bool {
        self.0.add(Call::Open {
            round,
            items: items.to_vec(),
            owner,
            names: names.to_vec(),
            unheard: unheard.to_vec(),
        });
        !*self.0.refuses.lock().unwrap()
    }

    fn interrupt(&mut self, round: u64) {
        self.0.add(Call::Interrupt(round));
    }

    fn join(&mut self, round: u64, id: u64) -> bool {
        self.0.add(Call::Join(round, id));
        !*self.0.refuses.lock().unwrap()
    }

    fn settle(&mut self, id: u64, outcome: Outcome) {
        self.0.add(Call::Settle(id, outcome));
    }

    fn cut(&mut self, round: u64, heard: Option<&Heard>, unsaid: &[String], lost: &[String]) {
        self.0.add(Call::Cut {
            round,
            heard: heard.cloned(),
            unsaid: unsaid.to_vec(),
            lost: lost.to_vec(),
        });
    }

    fn owners(&self) -> Option<Vec<String>> {
        self.0.owners.lock().unwrap().clone()
    }
}

pub(super) struct FakeMouth(pub(super) Book);

impl Mouth for FakeMouth {
    fn play(&self, _clip: &Clip) -> Played {
        Played::Finished
    }

    fn stop(&self) {
        self.0.add(Call::Stop);
    }

    fn position(&self) -> Option<u64> {
        let now = *self.0.clock.lock().unwrap();
        let sounding = *self.0.sounding.lock().unwrap();
        sounding.map(|(since, _)| now - since)
    }
}

pub(super) struct FakeLog(pub(super) Shared<Vec<Entry>>);

impl Log for FakeLog {
    fn record(&mut self, entry: &Entry) {
        self.0.lock().unwrap().push(entry.clone());
    }
}
