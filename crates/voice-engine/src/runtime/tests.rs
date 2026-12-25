//! 第四节第 3 条：假的五样东西、真的钟，跑一句来回；关掉以后线程都退出。只核对先后，不依赖时间的精确值。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use voice_hear::{Config, Embedder, Hearer, Roster, Vad};
use voice_turn::Outcome;

use super::{Engine, Gate, Got, Parts, Shared, dispatch, mouth};
use crate::{
    Brain, Clip, EngineConfig, Entry, Heard, Job, Line, Log, Mouth, Msg, Played, Recognizer,
    Spoken, Synthesizer, Thought, Transcript,
};

type Journal = Arc<Mutex<Vec<String>>>;

fn note(journal: &Journal, what: String) {
    journal.lock().unwrap().push(what);
}

/// 一块的平均幅度高过 0.05 就是在说。
#[derive(Default)]
struct LoudVad(bool);

impl Vad for LoudVad {
    fn accept(&mut self, samples: &[f32]) {
        let sum: f32 = samples.iter().map(|s| s.abs()).sum();
        self.0 = sum > 0.05 * f32::from(u16::try_from(samples.len()).unwrap());
    }

    fn speaking(&self) -> bool {
        self.0
    }
}

struct FlatEmbedder;

impl Embedder for FlatEmbedder {
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        samples
            .iter()
            .any(|s| s.abs() > 0.05)
            .then(|| vec![1.0, 0.0])
    }
}

struct FakeRecognizer(Journal);

impl Recognizer for FakeRecognizer {
    fn transcribe(&mut self, _audio: &[f32]) -> Result<Transcript, String> {
        note(&self.0, "认字".to_string());
        Ok(Transcript {
            text: "小满，你好".to_string(),
            clear: true,
        })
    }
}

struct FakeBrain(Journal, Sender<u64>);

impl Brain for FakeBrain {
    fn record(&mut self, line: &Line) -> u64 {
        note(&self.0, format!("记台本 {}", line.text));
        1
    }

    fn open(
        &mut self,
        round: u64,
        _items: &[u64],
        _owner: bool,
        _names: &[String],
        _unheard: &[u64],
    ) -> bool {
        note(&self.0, format!("开始 {round}"));
        self.1.send(round).is_ok()
    }

    fn interrupt(&mut self, round: u64) {
        note(&self.0, format!("打断 {round}"));
    }

    fn join(&mut self, _round: u64, _id: u64) -> bool {
        false
    }

    fn settle(&mut self, id: u64, outcome: Outcome) {
        note(&self.0, format!("结局 {id} {outcome:?}"));
    }

    fn cut(&mut self, _round: u64, _heard: Option<&Heard>, _unsaid: &[String]) {}

    fn owners(&self) -> Option<Vec<String>> {
        None
    }
}

struct FakeSynth(Journal);

impl Synthesizer for FakeSynth {
    fn synthesize(&mut self, text: &str) -> Result<Clip, String> {
        note(&self.0, format!("合成 {text}"));
        Ok(Clip {
            audio: text.as_bytes().to_vec(),
            duration: 50,
        })
    }
}

/// 播一段要 `millis` 毫秒，叫停了就提前回。
struct FakeMouth {
    journal: Journal,
    millis: u64,
    stopped: AtomicBool,
}

impl Mouth for FakeMouth {
    fn play(&self, clip: &Clip) -> Played {
        note(
            &self.journal,
            format!("播 {}", String::from_utf8_lossy(&clip.audio)),
        );
        self.stopped.store(false, Ordering::SeqCst);
        let until = Instant::now() + Duration::from_millis(self.millis);
        while Instant::now() < until {
            if self.stopped.load(Ordering::SeqCst) {
                note(&self.journal, "被停了".to_string());
                return Played::Stopped;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        note(&self.journal, "播完".to_string());
        Played::Finished
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }

    fn position(&self) -> Option<u64> {
        None
    }
}

struct FakeLog(Arc<Mutex<Vec<Entry>>>);

impl Log for FakeLog {
    fn record(&mut self, entry: &Entry) {
        self.0.lock().unwrap().push(entry.clone());
    }
}

/// 起一个引擎：名字是「小满」，嘴播一段要 `millis` 毫秒。交回引擎、账、开始一轮时报轮编号的那一头。
fn engine(millis: u64) -> (Engine, Journal, std::sync::mpsc::Receiver<u64>) {
    let journal: Journal = Arc::default();
    let (rounds, started) = channel();
    let parts = Parts {
        hearer: Hearer::new(
            LoudVad::default(),
            FlatEmbedder,
            Config::default(),
            Roster::new(),
        ),
        recognizer: Box::new(FakeRecognizer(Arc::clone(&journal))),
        brain: Box::new(FakeBrain(Arc::clone(&journal), rounds)),
        synthesizer: Box::new(FakeSynth(Arc::clone(&journal))),
        mouth: Arc::new(FakeMouth {
            journal: Arc::clone(&journal),
            millis,
            stopped: AtomicBool::new(false),
        }),
        log: Box::new(FakeLog(Arc::default())),
        speakable: Box::new(|text: &str| Some(text.to_string())),
        config: EngineConfig {
            names: vec!["小满".to_string()],
            ..EngineConfig::default()
        },
    };
    (Engine::start(parts).unwrap(), journal, started)
}

/// 交 1 秒人声、0.5 秒静音（20 毫秒一块），等它开始一轮，交两句字和结束。交回轮的编号。
fn exchange(engine: &Engine, started: &std::sync::mpsc::Receiver<u64>) -> u64 {
    let handle = engine.handle();
    for _ in 0..50 {
        handle.hear(vec![0.3; 320]);
    }
    for _ in 0..25 {
        handle.hear(vec![0.0; 320]);
    }
    let round = started.recv_timeout(Duration::from_secs(3)).unwrap();
    let text = "好的。我在。".to_string();
    handle.brain(Thought::Text { round, text });
    handle.brain(Thought::Ended { round });
    round
}

/// 等账上有 `count` 笔满足 `test` 的，最多等 3 秒。
fn wait_for(journal: &Journal, count: usize, test: impl Fn(&str) -> bool) -> bool {
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        if journal.lock().unwrap().iter().filter(|s| test(s)).count() >= count {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn a_short_exchange_runs_on_real_threads_in_order_and_shuts_down() {
    let (engine, journal, started) = engine(50);
    let round = exchange(&engine, &started);
    assert!(
        wait_for(&journal, 1, |s| s == "结局 1 Answered"),
        "{journal:?}"
    );
    assert_eq!(engine.shutdown(), 5);
    let seen = journal.lock().unwrap().clone();
    let at = |what: &str| seen.iter().position(|s| s == what).unwrap();
    let order = [
        "认字".to_string(),
        "记台本 小满，你好".to_string(),
        format!("开始 {round}"),
        "合成 好的。".to_string(),
        "合成 我在。".to_string(),
        "播 好的。".to_string(),
        "播 我在。".to_string(),
    ];
    let places: Vec<usize> = order.iter().map(|what| at(what)).collect();
    assert!(places.is_sorted(), "{seen:?}");
    // 所有线程退出、引擎丢掉以后，没有谁还拿着假的那几样。
    assert_eq!(Arc::strong_count(&journal), 1, "{seen:?}");
}

#[test]
fn shutting_down_while_the_mouth_is_playing_stops_every_thread() {
    let (engine, journal, started) = engine(10_000);
    exchange(&engine, &started);
    assert!(wait_for(&journal, 1, |s| s.starts_with("播 ")));
    let begun = Instant::now();
    assert_eq!(engine.shutdown(), 5);
    assert!(begun.elapsed() < Duration::from_secs(3));
    assert!(journal.lock().unwrap().iter().any(|s| s == "被停了"));
    assert_eq!(Arc::strong_count(&journal), 1);
}

#[test]
fn the_gate_refuses_a_segment_queued_before_a_stop() {
    let gate = Gate::default();
    assert!(gate.arm(0));
    assert!(!gate.stale());
    gate.stopped();
    // 嘴的线程在播的是停下以前排的：心脏的线程要再叫一次停。
    assert!(gate.stale());
    gate.disarm();
    assert!(!gate.stale());
    assert!(!gate.arm(0));
    assert!(gate.arm(1));
}

/// 嘴的线程：停下以前排的那一段不播，报被停了；停下以后排的照常播。
#[test]
fn the_mouth_thread_skips_a_segment_queued_before_a_stop() {
    let journal: Journal = Arc::default();
    let fake = FakeMouth {
        journal: Arc::clone(&journal),
        millis: 10,
        stopped: AtomicBool::new(false),
    };
    let shared = Arc::new(Shared::new(Arc::new(fake), 8));
    let worker = Arc::clone(&shared);
    let thread = std::thread::spawn(move || mouth(&worker));
    let clip = |text: &str| Clip {
        audio: text.as_bytes().to_vec(),
        duration: 10,
    };
    shared.gate.stopped();
    shared.play.send((7, clip("旧的"), 0));
    shared.play.send((8, clip("新的"), 1));
    let mut got = Vec::new();
    while got.len() < 3 {
        match shared.inbox.recv(Some(Duration::from_secs(3))) {
            Got::Item(Msg::Mouth(spoken)) => got.push(spoken),
            other => panic!("{other:?}"),
        }
    }
    shared.close();
    thread.join().unwrap();
    assert_eq!(
        got,
        [
            Spoken::Stopped { id: 7 },
            Spoken::Started { id: 8 },
            Spoken::Ended { id: 8 },
        ]
    );
    assert_eq!(*journal.lock().unwrap(), ["播 新的", "播完"]);
}

/// 心脏交回的活分到各个队列：「不合成了」只丢那一轮排着的。
#[test]
fn jobs_go_to_their_queues() {
    let fake = FakeMouth {
        journal: Arc::default(),
        millis: 0,
        stopped: AtomicBool::new(false),
    };
    let shared = Shared::new(Arc::new(fake), 8);
    for (round, id) in [(1, 1), (1, 2), (2, 3)] {
        let text = format!("第{id}句");
        dispatch(&shared, Job::Synthesize { round, id, text });
    }
    dispatch(&shared, Job::Forget { round: 1 });
    let got = shared.synth.recv(Some(Duration::ZERO));
    assert_eq!(got, Got::Item((2, 3, "第3句".to_string())));
    assert_eq!(shared.synth.recv(Some(Duration::ZERO)), Got::Timeout);
    let audio = vec![0.5; 4];
    dispatch(&shared, Job::Recognize { piece: 9, audio });
    assert_eq!(
        shared.recognize.recv(Some(Duration::ZERO)),
        Got::Item((9, vec![0.5; 4]))
    );
}

/// 字排得再多，别的消息一条都不丢：少一条「结束了」，心脏会一直等。
#[test]
fn a_flood_of_text_never_pushes_out_the_other_messages() {
    let fake = FakeMouth {
        journal: Arc::default(),
        millis: 0,
        stopped: AtomicBool::new(false),
    };
    let shared = Shared::new(Arc::new(fake), 8);
    let round = 1;
    shared.inbox.send(Msg::Brain(Thought::Ended { round }));
    for _ in 0..crate::INBOX_MAX + 5 {
        let text = "字".to_string();
        shared.inbox.send(Msg::Brain(Thought::Text { round, text }));
    }
    assert_eq!(shared.inbox.take_dropped(), 5);
    let first = shared.inbox.recv(Some(Duration::ZERO));
    assert_eq!(first, Got::Item(Msg::Brain(Thought::Ended { round })));
}

mod ear;
mod enroll;
