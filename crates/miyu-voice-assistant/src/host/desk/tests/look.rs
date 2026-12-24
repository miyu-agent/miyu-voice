//! 施工 LV-79：开轮以前向打开场景的包要一张画面（`<notify>.look`）：要什么、回来的放进 `to` 的最前面、谁也不冒充主人、没有画面
//! 的几种照常开轮，记的是哪一种。

use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::Duration;

use serde_json::{Value, json};
use voice_engine::{Brain, Line};
use voice_floor::{Reason, To};
use voice_hear::Confidence;

use super::{arrive, calls, line, rig, start};
use crate::host::desk::{Desk, SceneRequest, Shared, TalkBrain, Work};
use crate::host::journal::Journal;
use crate::host::writing::Class;

struct Rig {
    core: miyu_ext::FakeCore,
    desk: Desk,
    shared: Arc<Shared>,
    journal: Arc<Journal>,
    queue: Receiver<Work>,
}

/// 开着场景 `s1`（场所 `live:test`，主人是「阿青」），打开它的包在总线上叫 `stage`；要画面照 `answer` 回。
fn scene(look: bool, answer: impl Fn() -> Result<Value, Value> + Send + Sync + 'static) -> Rig {
    let (core, client, _) = rig();
    core.answer("bus.call", move |_| answer());
    let shared = Arc::new(Shared::default());
    *shared.owners.lock().unwrap() = vec!["阿青".to_string()];
    let journal = Arc::new(Journal::new(None));
    let mut desk = Desk::new(
        client,
        Arc::clone(&shared),
        Arc::clone(&journal),
        String::new(),
        String::new(),
    );
    let (work, queue) = sync_channel(16);
    let _ = shared.work.set(work);
    let (reply, opened) = sync_channel(1);
    desk.handle(Work::Scene {
        request: SceneRequest {
            on: true,
            venue: "live:test".to_string(),
            session: "live-1".to_string(),
            owner: "live:owner".to_string(),
            notify: Some("stage".to_string()),
            from: Some("live".to_string()),
            banned: Vec::new(),
            look,
        },
        reply,
    });
    opened.try_recv().unwrap().unwrap();
    Rig {
        core,
        desk,
        shared,
        journal,
        queue,
    }
}

impl Rig {
    /// 画面回来（没有的也算），接着做。
    fn carry(&mut self) {
        let next = self.queue.recv_timeout(Duration::from_secs(10)).unwrap();
        self.desk.handle(next);
    }

    fn asked(&self) -> Vec<Value> {
        self.params("bus.call")
    }

    fn responds(&self) -> Vec<Value> {
        self.params("session.respond")
    }

    fn params(&self, method: &str) -> Vec<Value> {
        calls(&self.core)
            .into_iter()
            .filter(|(name, _)| name == method)
            .map(|(_, params)| params)
            .collect()
    }

    /// 日志里要画面得了什么。
    fn got(&self) -> Vec<Value> {
        self.journal
            .recent()
            .iter()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|line| line["kind"] == "look")
            .map(|line| line["got"].clone())
            .collect()
    }

    /// 听到一句（序号从 10 起）。
    fn heard(&mut self, id: &str, speaker: &str, to: To, confidence: Confidence) {
        self.desk.handle(Work::Record {
            id: id.to_string(),
            line: Line {
                to,
                confidence,
                ..line(speaker, "看看这个。")
            },
        });
    }
}

#[test]
fn the_picture_goes_first_and_belongs_to_nobody() {
    let mut rig = scene(true, || Ok(json!({"seq": 50})));
    arrive(&mut rig.desk, &rig.shared, 5, Class::Named);
    let ids = ["T5".to_string()];
    let (work, _keep) = sync_channel(4);
    let mut brain = TalkBrain::new(work, Arc::clone(&rig.journal), Arc::clone(&rig.shared));
    brain.invite(&ids);
    rig.desk.handle(Work::Invite { ids: ids.to_vec() });
    assert!(rig.responds().is_empty(), "画面还没来");
    rig.carry();
    assert_eq!(
        rig.asked(),
        [json!({"name": "stage", "method": "look",
            "params": {"session": "live-1", "venue": "live:test"}})]
    );
    let respond = &rig.responds()[0];
    assert_eq!(respond["to"], json!([50, 5]));
    assert_eq!(
        respond["facts"],
        json!([{"kind": "another-line", "text":
            "<another-line>You are replying to msg=m5 only. Other messages are handled separately.</another-line>"}])
    );
    brain.start(&start(
        1,
        Reason::Named,
        &ids.each_ref().map(String::as_str),
    ));
    assert_eq!(rig.shared.seqs_of(1), [5]);
    assert_eq!(rig.got(), [json!({"seq": 50})]);
}

/// 没说给得了画面的场景、关了场景以后：不要。
#[test]
fn a_scene_without_pictures_is_not_asked() {
    let mut rig = scene(false, || Ok(json!({"seq": 50})));
    arrive(&mut rig.desk, &rig.shared, 5, Class::Owner);
    assert_eq!(rig.responds()[0]["to"], json!([5]));
    assert!(rig.asked().is_empty());

    let mut rig = scene(true, || Ok(json!({"seq": 50})));
    rig.desk.lost_scene();
    arrive(&mut rig.desk, &rig.shared, 5, Class::Owner);
    assert_eq!(rig.responds()[0]["to"], json!([5]));
    assert!(rig.asked().is_empty());
}

/// 说明是主人的：回的全是主人说的才说。认得不确定的、别人的、混了一条别人的、一条都不回的（只带事实开），都不说。
#[test]
fn only_a_round_that_answers_the_owner_alone_says_so() {
    let owner = |rig: &Rig| rig.asked().last().unwrap()["params"]["owner"].clone();
    let sure = |rig: &mut Rig, id: &str| rig.heard(id, "阿青", To::Ai, Confidence::Sure);
    let opened = |hear: &dyn Fn(&mut Rig), reason: Reason, lines: &[&str]| {
        let mut rig = scene(true, || Ok(json!({})));
        hear(&mut rig);
        rig.desk.handle(Work::Start(start(1, reason, lines)));
        rig.carry();
        owner(&rig)
    };
    let one = opened(&|rig| sure(rig, "L1"), Reason::Addressed, &["L1"]);
    assert_eq!(one, true);
    let unsure = opened(
        &|rig| rig.heard("L1", "阿青", To::Unsure, Confidence::Sure),
        Reason::CutOff,
        &["L1"],
    );
    assert_eq!(unsure, true, "主播的声音，不管是不是对 AI 说的");
    let mixed = opened(
        &|rig| {
            sure(rig, "L1");
            rig.heard("L2", "#2", To::Unsure, Confidence::Sure);
        },
        Reason::CutOff,
        &["L1", "L2"],
    );
    assert_eq!(mixed, Value::Null, "混了一条别人的");
    let likely = opened(
        &|rig| rig.heard("L1", "阿青", To::Ai, Confidence::Likely),
        Reason::Addressed,
        &["L1"],
    );
    assert_eq!(likely, Value::Null, "认得不确定");
    let facts = opened(&|rig| sure(rig, "L1"), Reason::Silence, &[]);
    assert_eq!(facts, Value::Null, "只带事实开的");

    for (class, says) in [(Class::Owner, json!(true)), (Class::Paid, Value::Null)] {
        let mut rig = scene(true, || Ok(json!({})));
        super::post(&mut rig.desk, &rig.shared, 5, class);
        rig.carry();
        assert_eq!(owner(&rig), says, "{class:?}");
    }
}

/// 没有画面的几种都照常开轮，日志里分得开：现在没有、和上一张一样、报错。
#[test]
fn a_round_without_a_picture_starts_as_usual() {
    let run = |answer: Result<Value, Value>| {
        let mut rig = scene(true, move || answer.clone());
        arrive(&mut rig.desk, &rig.shared, 5, Class::Owner);
        rig.carry();
        assert_eq!(rig.responds()[0]["to"], json!([5]));
        rig.got()[0].clone()
    };
    assert_eq!(run(Ok(json!({}))), "none");
    assert_eq!(run(Ok(json!({"same": true}))), "same");
    let refused = run(Err(
        json!({"code": -32010, "message": "no camera", "data": {"reason": "method_failed"}}),
    ));
    assert_eq!(refused["reason"], "method_failed");
}

/// 1.5 秒没有回：照常开轮；晚到的那张没有人要，下一轮照样自己要一张。
#[test]
fn a_late_picture_is_not_waited_for_and_does_not_reach_the_next_round() {
    let first = std::sync::atomic::AtomicBool::new(true);
    let mut rig = scene(true, move || {
        if first.swap(false, std::sync::atomic::Ordering::SeqCst) {
            std::thread::sleep(Duration::from_secs(2));
            return Ok(json!({"seq": 50}));
        }
        Ok(json!({"seq": 51}))
    });
    let began = std::time::Instant::now();
    arrive(&mut rig.desk, &rig.shared, 5, Class::Owner);
    let next = rig.queue.recv_timeout(Duration::from_secs(10)).unwrap();
    let waited = began.elapsed();
    assert!(
        waited >= Duration::from_millis(1_400) && waited < Duration::from_millis(1_950),
        "{waited:?}"
    );
    rig.desk.handle(next);
    assert_eq!(rig.responds()[0]["to"], json!([5]));
    assert!(rig.got()[0]["message"].is_string(), "{:?}", rig.got());

    super::push(
        &mut rig.desk,
        &rig.shared,
        "live-1",
        json!({"kind": "turn.started", "seq": 60, "turn": 60, "body": {"trigger": 5, "triggers": [5]}}),
    );
    super::push(
        &mut rig.desk,
        &rig.shared,
        "live-1",
        json!({"kind": "turn.ended", "seq": 61, "turn": 60, "body": {"reason": "completed"}}),
    );
    arrive(&mut rig.desk, &rig.shared, 6, Class::Owner);
    rig.carry();
    assert_eq!(rig.responds()[1]["to"], json!([51, 6]));
}

/// 收回以后只带事实重写的：`to` 就是那一张，事实照带。
#[test]
fn a_round_from_facts_alone_answers_the_picture_with_its_facts() {
    let mut rig = scene(true, || Ok(json!({"seq": 50})));
    rig.desk.handle(Work::Start(start(1, Reason::Silence, &[])));
    rig.carry();
    assert_eq!(
        rig.responds()[0],
        json!({"session": "live-1", "to": [50], "facts": [{"kind": "voice", "text":
            "<turn-note>Nobody has spoken for 45 seconds. Calling stay_silent keeps you silent this turn.</turn-note>"}]})
    );
}
