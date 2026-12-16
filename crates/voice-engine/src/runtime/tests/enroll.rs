//! 施工 LV-5：[`crate::Handle::enroll`] 登记的人，耳朵在下一段话里就认得出来。

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use voice_floor::Start;
use voice_hear::{Config, Hearer, Roster};

use super::{FakeLog, FakeMouth, FakeRecognizer, FakeSynth, FlatEmbedder, Journal, LoudVad};
use crate::{Brain, Engine, EngineConfig, Heard, Line, Parts};

/// 只记下每一行台本是谁说的。
struct Speakers(Arc<Mutex<Vec<String>>>);

impl Brain for Speakers {
    fn record(&mut self, line: &Line) -> String {
        self.0.lock().unwrap().push(line.speaker.clone());
        "L1".to_string()
    }

    fn start(&mut self, _start: &Start) {}

    fn merge(&mut self, _round: u64, _lines: &[String]) {}

    fn interrupt(&mut self, _round: u64, _heard: &Heard) {}

    fn cancel(&mut self, _round: u64) {}

    fn unsaid(&mut self, _round: u64, _texts: &[String]) {}
}

/// 起一个引擎（花名册是空的），`enroll` 的先登记「阿青」（声纹同假的声纹提取交回的），再说 1 秒话、静 0.5 秒；
/// 交回台本里记下的说话人。
fn speakers(enroll: bool) -> Vec<String> {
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
    if enroll {
        handle.enroll("阿青", vec![1.0, 0.0]);
    }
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
    assert_eq!(speakers(true), ["阿青"]);
    // 没登记的：1 秒不够新开一个人，认不出。
    assert_eq!(speakers(false), [crate::UNKNOWN]);
}
