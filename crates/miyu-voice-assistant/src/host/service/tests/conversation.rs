//! 施工 LV-9：总线上的 `conversation`。参数照约定检查；引擎起来以后才登记；`scene` 等调核心的那一头切完，再让引擎停下、
//! 关掉「对它说」，回应带插件名和 AI 的叫法；`write` 只收打开场景的那个包的，先把行号交给调核心的那一头、再交给引擎。

use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use miyu_ext::{Extension, FakeCore};
use serde_json::{Map, Value, json};
use voice_engine::{
    Brain, Clip, Engine, EngineConfig, Entry, Heard, Line, Log, Mouth, Parts, Played, Recognizer,
    Synthesizer, Transcript,
};
use voice_hear::{Config, Embedder, Hearer, Roster, Vad};
use voice_turn::{Event, Outcome};

use crate::host::desk::{Scene, Work};
use crate::host::service::Service;
use crate::host::settings::Settings;
use crate::host::words::since::Kind;

mod brief;
mod kinds;
mod look;
mod plain_after;
mod speak_max;

struct Silent;
impl Vad for Silent {
    fn accept(&mut self, _samples: &[f32]) {}
    fn speaking(&self) -> bool {
        false
    }
}
struct NoVoice;
impl Embedder for NoVoice {
    fn embed(&mut self, _samples: &[f32]) -> Option<Vec<f32>> {
        None
    }
}
struct Deaf;
impl Recognizer for Deaf {
    fn transcribe(&mut self, _audio: &[f32]) -> Result<Transcript, String> {
        Err("deaf".to_string())
    }
}
struct Mute;
impl Synthesizer for Mute {
    fn synthesize(&mut self, _text: &str) -> Result<Clip, String> {
        Err("mute".to_string())
    }
}
struct Quiet;
impl Mouth for Quiet {
    fn play(&self, _clip: &Clip) -> Played {
        Played::Finished
    }
    fn stop(&self) {}
    fn position(&self) -> Option<u64> {
        None
    }
}
/// 开始的轮记下来：轮号、回的几条。
type Starts = Arc<Mutex<Vec<(u64, Vec<u64>)>>>;
struct Opens(Starts);
impl Brain for Opens {
    fn record(&mut self, _line: &Line) -> u64 {
        1
    }
    fn open(
        &mut self,
        round: u64,
        items: &[u64],
        _owner: bool,
        _names: &[String],
        _unheard: &[u64],
    ) -> bool {
        self.0.lock().unwrap().push((round, items.to_vec()));
        true
    }
    fn interrupt(&mut self, _round: u64) {}
    fn join(&mut self, _round: u64, _id: u64) -> bool {
        false
    }
    fn settle(&mut self, _id: u64, _outcome: Outcome) {}
    fn cut(&mut self, _round: u64, _heard: Option<&Heard>, _unsaid: &[String]) {}
    fn owners(&self) -> Option<Vec<String>> {
        None
    }
}
struct Entries(Arc<Mutex<Vec<Entry>>>);
impl Log for Entries {
    fn record(&mut self, entry: &Entry) {
        self.0.lock().unwrap().push(entry.clone());
    }
}

struct Rig {
    core: FakeCore,
    service: Arc<Service>,
    work: Receiver<Work>,
    starts: Starts,
    entries: Arc<Mutex<Vec<Entry>>>,
    _engine: Engine,
}

/// 试用包的方法接在假核心上；引擎是真的（听、认字、合成、嘴都是假的），调核心的那一头换成一条交回来的队列。
fn rig() -> Rig {
    let dir = std::env::temp_dir().join(format!("miyu-voice-trial-conv-{}", std::process::id()));
    let service = Service::new(
        dir.join("cache"),
        None,
        crate::host::service::Options::group(),
    );
    *service.settings.lock().unwrap() = Settings {
        names: vec!["小满".to_string()],
        ..Settings::default()
    };
    let mut ext = Extension::new("t", "0");
    service.register(&mut ext);
    let core = FakeCore::start(ext, Map::new());
    let (starts, entries) = (Arc::default(), Arc::default());
    let engine = Engine::start(Parts {
        hearer: Hearer::new(Silent, NoVoice, Config::default(), Roster::new()),
        recognizer: Box::new(Deaf),
        brain: Box::new(Opens(Arc::clone(&starts))),
        synthesizer: Box::new(Mute),
        mouth: Arc::new(Quiet),
        log: Box::new(Entries(Arc::clone(&entries))),
        speakable: Box::new(|text: &str| Some(text.to_string())),
        config: EngineConfig::default(),
    })
    .unwrap();
    let (sender, work) = channel();
    let _ = service.shared.work.set(sender.clone());
    let _ = service.work.set(sender);
    let _ = service.handle.set(engine.handle());
    Rig {
        core,
        service,
        work,
        starts,
        entries,
        _engine: engine,
    }
}

fn call(core: &FakeCore, method: &str, params: &Value, from: Option<&str>) -> Value {
    let mut call = json!({"method": method, "params": params});
    if let Some(from) = from {
        call["from"] = from.into();
    }
    core.request("method.call", call)
}

fn scene_params() -> Value {
    json!({"on": true, "venue": "live:test", "session": "s9", "owner": "live:owner", "notify": "fake-stage"})
}

/// 引擎起来以前不登记（`bus.list` 的 `ready` 照它）；参数不对的回 `bad_params`；还没起来的回 `not_ready`。
#[test]
fn the_methods_wait_for_the_engine_and_check_their_params() {
    let dir = std::env::temp_dir().join(format!("miyu-voice-trial-conv0-{}", std::process::id()));
    let service = Service::new(
        dir.join("cache"),
        None,
        crate::host::service::Options::group(),
    );
    let mut ext = Extension::new("t", "0");
    service.register(&mut ext);
    let core = FakeCore::start(ext, Map::new());
    let registered: Vec<String> = core
        .methods()
        .iter()
        .filter_map(|method| method["name"].as_str().map(str::to_string))
        .collect();
    assert!(
        registered
            .iter()
            .all(|name| !name.starts_with("conversation.")),
        "{registered:?}"
    );
    for bad in [
        json!({}),
        json!({"on": true, "venue": "talk:local", "session": "s9", "owner": "live:owner"}),
        json!({"on": true, "venue": "live:test", "session": "s9", "owner": "talk:owner"}),
        json!({"on": true, "venue": "live:", "session": "s9", "owner": "live:owner"}),
        json!({"on": true, "venue": "live:test", "session": "", "owner": "live:owner"}),
        json!({"on": true, "venue": "live:test", "session": "s9", "owner": "live:owner", "notify": 3}),
    ] {
        let refused = call(&core, "conversation.scene", &bad, Some("fake-live"));
        assert_eq!(
            refused["error"]["data"]["reason"], "bad_params",
            "{bad}: {refused}"
        );
    }
    let refused = call(
        &core,
        "conversation.scene",
        &scene_params(),
        Some("fake-live"),
    );
    assert_eq!(refused["error"]["data"]["reason"], "not_ready", "{refused}");
    let status = call(&core, "conversation.status", &json!({}), None);
    assert_eq!(
        status,
        json!({"scene": null, "address": false, "people": [], "names": [], "banned": 0, "plain_after_ms": 0,
               "speak_max_ms": 0, "units": 0, "writing": 0})
    );
}

/// `scene`：切成了以后告诉引擎换了会话（不是「让它停」），「对它说」算关了，回应带插件名和叫法；调核心的那一头拒了的照样
/// 回错误、引擎不动。`miyu listen stop` 照旧是「让它停」。
#[test]
fn a_scene_answers_with_plugins_and_names_and_quiets_the_engine() {
    let rig = rig();
    let answered = call(&rig.core, "talk", &json!({"to": "on"}), None);
    assert_eq!(answered["on"], true, "{answered}");
    let work = rig.work;
    let desk = std::thread::spawn(move || {
        let mut seen = Vec::new();
        while let Ok(next) = work.recv_timeout(Duration::from_secs(3)) {
            if let Work::Scene { request, reply } = &next {
                let result = if request.from.as_deref() == Some("refused") {
                    Err(miyu_ext::MethodError::new("busy", "no"))
                } else {
                    Ok(())
                };
                reply.try_send(result).unwrap();
            }
            seen.push(next);
        }
        seen
    });
    let refused = call(
        &rig.core,
        "conversation.scene",
        &scene_params(),
        Some("refused"),
    );
    assert_eq!(refused["error"]["data"]["reason"], "busy", "{refused}");
    assert_eq!(call(&rig.core, "status", &json!({}), None)["on"], true);
    let answer = call(
        &rig.core,
        "conversation.scene",
        &scene_params(),
        Some("fake-live"),
    );
    assert_eq!(
        answer,
        json!({"plugins": ["voice-assistant-silent"], "names": ["小满"]})
    );
    let status = call(&rig.core, "conversation.status", &json!({}), None);
    assert_eq!(status["address"], false);
    assert_eq!(status["names"], json!(["小满"]));
    // 施工 LV-11：切换只交「换了会话」，不再交「让它停」和「对它说」关。
    let controls: Vec<String> = rig.service.journal.recent();
    let tail = controls[controls.len() - 2..].join("\n");
    assert!(tail.contains("Scene"), "{tail}");
    let all = controls.join("\n");
    assert!(
        !all.contains("Stop") && !all.contains("Talk(false)"),
        "{all}"
    );
    assert_eq!(
        call(&rig.core, "stop", &json!({}), None),
        json!({"stopped": true})
    );
    let last = rig.service.journal.recent().pop().unwrap_or_default();
    assert!(last.contains("Stop"), "{last}");
    let off = call(
        &rig.core,
        "conversation.scene",
        &json!({"on": false}),
        Some("fake-live"),
    );
    assert_eq!(off, json!({}));
    let seen = desk.join().unwrap();
    let requests: Vec<(bool, Option<String>, String, Option<String>)> = seen
        .iter()
        .filter_map(|work| match work {
            Work::Scene { request, .. } => Some((
                request.on,
                request.from.clone(),
                request.session.clone(),
                request.notify.clone(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        requests,
        [
            (
                true,
                Some("refused".to_string()),
                "s9".to_string(),
                Some("fake-stage".to_string())
            ),
            (
                true,
                Some("fake-live".to_string()),
                "s9".to_string(),
                Some("fake-stage".to_string())
            ),
            (false, Some("fake-live".to_string()), String::new(), None),
        ]
    );
    assert!(rig.entries.lock().unwrap().iter().any(|entry| matches!(
        entry,
        Entry::Turn {
            event: Event::Scene,
            ..
        }
    )));
}

/// `write`：没有场景、不是打开场景的那个包的回 `no_scene`；收下的先交给调核心的那一头，再交给引擎（开始一轮，
/// 回的就是这个序号）。
#[test]
fn a_write_from_the_opener_books_the_line_then_reaches_the_engine() {
    let rig = rig();
    let paid = json!({"seq": 40, "from": "样本观众", "text": "加油", "kind": "paid", "words": ["样本观众"]});
    let refused = call(&rig.core, "conversation.write", &paid, Some("fake-live"));
    assert_eq!(refused["error"]["data"]["reason"], "no_scene", "{refused}");
    *rig.service.shared.scene.lock().unwrap() = Some(Scene {
        venue: "live:test".to_string(),
        session: "s9".to_string(),
        owner: "live:owner".to_string(),
        notify: None,
        from: Some("fake-live".to_string()),
        banned: 3,
    });
    let refused = call(&rig.core, "conversation.write", &paid, Some("other"));
    assert_eq!(refused["error"]["data"]["reason"], "no_scene", "{refused}");
    for bad in [
        json!({"from": "样本观众", "text": "加油", "kind": "plain"}),
        json!({"seq": 40, "from": "样本观众", "text": " ", "kind": "plain"}),
        json!({"seq": 40, "from": "样本观众", "text": "加油", "kind": "loud"}),
        json!({"seq": 40, "from": "样本观众", "text": "加油", "kind": "paid", "words": [1]}),
    ] {
        let refused = call(&rig.core, "conversation.write", &bad, Some("fake-live"));
        assert_eq!(
            refused["error"]["data"]["reason"], "bad_params",
            "{bad}: {refused}"
        );
    }
    assert_eq!(
        call(&rig.core, "status", &json!({}), None)["scene"],
        "live:test"
    );
    assert_eq!(
        call(&rig.core, "conversation.status", &json!({}), None)["scene"],
        "live:test"
    );
    // 施工 LV-14：只交回禁词的个数。
    assert_eq!(
        call(&rig.core, "conversation.status", &json!({}), None)["banned"],
        3
    );
    assert_eq!(
        call(&rig.core, "conversation.write", &paid, Some("fake-live")),
        json!({})
    );
    let booked = rig.work.recv_timeout(Duration::from_secs(3)).unwrap();
    let Work::Text(booked) = booked else {
        panic!("{booked:?}");
    };
    assert_eq!((booked.session.as_str(), booked.seq), ("s9", 40));
    assert_eq!((booked.item.kind, booked.owner), (Kind::Paid, false));
    assert!(super::wait(&|| !rig.starts.lock().unwrap().is_empty()));
    assert_eq!(rig.starts.lock().unwrap()[0].1, [40]);
}

/// 施工 LV-14：`banned` 照总线约定查（不是数组、多于 2000 个、一个词多于 64 个字、不是字符串的回 `bad_params`）；切成了交给
/// 引擎（空的、只有空白的不算）；同一个包再开换成新的一份；不带的照旧能用（老的调用方），引擎拿到的是空的；关掉作废。
#[test]
fn banned_words_are_checked_and_handed_to_the_engine() {
    let rig = rig();
    let work = rig.work;
    let desk = std::thread::spawn(move || {
        while let Ok(next) = work.recv_timeout(Duration::from_secs(3)) {
            if let Work::Scene { reply, .. } = next {
                reply.try_send(Ok(())).unwrap();
            }
        }
    });
    let long = "字".repeat(65);
    let many: Vec<String> = (0..2001).map(|n| format!("w{n}")).collect();
    for banned in [
        json!("坏词"),
        json!(many),
        json!([long]),
        json!(["坏词", 3]),
    ] {
        let mut params = scene_params();
        params["banned"] = banned;
        let refused = call(&rig.core, "conversation.scene", &params, Some("fake-live"));
        assert_eq!(
            refused["error"]["data"]["reason"], "bad_params",
            "{refused}"
        );
    }
    let banned_words = |rig_entries: &Arc<Mutex<Vec<Entry>>>| -> Vec<usize> {
        rig_entries
            .lock()
            .unwrap()
            .iter()
            .filter_map(|entry| match entry {
                Entry::Banned { words } => Some(*words),
                _ => None,
            })
            .collect()
    };
    let mut params = scene_params();
    params["banned"] = json!([" 坏词 ", "", "   ", "BadWord", "字".repeat(64)]);
    assert_eq!(
        call(&rig.core, "conversation.scene", &params, Some("fake-live"))["plugins"],
        json!(["voice-assistant-silent"])
    );
    let mut again = scene_params();
    again["banned"] = json!(["别的"]);
    call(&rig.core, "conversation.scene", &again, Some("fake-live"));
    call(
        &rig.core,
        "conversation.scene",
        &scene_params(),
        Some("fake-live"),
    );
    call(
        &rig.core,
        "conversation.scene",
        &json!({"on": false}),
        Some("fake-live"),
    );
    desk.join().unwrap();
    for _ in 0..100 {
        if banned_words(&rig.entries).len() == 4 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(banned_words(&rig.entries), [3, 1, 0, 0]);
}
