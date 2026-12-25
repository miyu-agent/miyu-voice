//! 施工 LV-5：[`crate::Handle::enroll`] 登记的人，耳朵在下一段话里就认得出来；施工 LV-33：改名、忘掉也在下一段话里生效。

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use voice_hear::{Config, Hearer, Roster};
use voice_turn::Outcome;

use super::{FakeLog, FakeMouth, FakeRecognizer, FakeSynth, FlatEmbedder, Journal, LoudVad};
use crate::{Brain, Engine, EngineConfig, Heard, Line, Parts};

/// 只记下每一行台本是谁说的。
struct Speakers(Arc<Mutex<Vec<String>>>);

impl Brain for Speakers {
    fn record(&mut self, line: &Line) -> u64 {
        self.0.lock().unwrap().push(line.speaker.clone());
        1
    }

    fn open(
        &mut self,
        _round: u64,
        _items: &[u64],
        _owner: bool,
        _names: &[String],
        _unheard: &[u64],
    ) -> bool {
        true
    }

    fn interrupt(&mut self, _round: u64) {}

    fn join(&mut self, _round: u64, _id: u64) -> bool {
        true
    }

    fn settle(&mut self, _id: u64, _outcome: Outcome) {}

    fn cut(&mut self, _round: u64, _heard: Option<&Heard>, _unsaid: &[String]) {}

    fn owners(&self) -> Option<Vec<String>> {
        None
    }
}

/// 起一个引擎（花名册是空的），先对把手做 `before`（例如登记「阿青」，声纹同假的声纹提取交回的），再说 1 秒话、静 0.5 秒；
/// 交回台本里记下的说话人。
fn speakers(before: impl Fn(&crate::Handle)) -> Vec<String> {
    let journal: Journal = Arc::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let parts = Parts {
        hearer: Hearer::new(
            LoudVad::default(),
            FlatEmbedder,
            Config::default(),
            Roster::new(),
        ),
        recognizer: Box::new(FakeRecognizer(Arc::clone(&journal))),
        brain: Box::new(Speakers(Arc::clone(&seen))),
        synthesizer: Box::new(FakeSynth(Arc::clone(&journal))),
        mouth: Arc::new(FakeMouth {
            journal: Arc::clone(&journal),
            millis: 10,
            stopped: AtomicBool::new(false),
        }),
        log: Box::new(FakeLog(Arc::default())),
        speakable: Box::new(|text: &str| Some(text.to_string())),
        config: EngineConfig::default(),
    };
    let engine = Engine::start(parts).unwrap();
    let handle = engine.handle();
    before(&handle);
    for _ in 0..50 {
        handle.hear(vec![0.3; 320]);
    }
    for _ in 0..25 {
        handle.hear(vec![0.0; 320]);
    }
    let until = Instant::now() + Duration::from_secs(3);
    while seen.lock().unwrap().is_empty() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(engine.shutdown(), 5);
    seen.lock().unwrap().clone()
}

#[test]
fn an_enrolled_voice_is_named_in_the_next_piece() {
    assert_eq!(
        speakers(|handle| handle.enroll("阿青", vec![1.0, 0.0])),
        ["阿青"]
    );
    // 没登记的：1 秒不够新开一个人，认不出。
    assert_eq!(speakers(|_| {}), [crate::UNKNOWN]);
}

#[test]
fn a_renamed_voice_is_named_anew_and_a_forgotten_one_is_not_named() {
    let renamed = speakers(|handle| {
        handle.enroll("阿青", vec![1.0, 0.0]);
        handle.rename("阿青", "小林");
    });
    assert_eq!(renamed, ["小林"]);
    let forgotten = speakers(|handle| {
        handle.enroll("阿青", vec![1.0, 0.0]);
        handle.forget("阿青");
    });
    assert_eq!(forgotten.len(), 1);
    assert_ne!(forgotten[0], "阿青");
    assert!(forgotten[0].starts_with('#'), "{forgotten:?}");
}
