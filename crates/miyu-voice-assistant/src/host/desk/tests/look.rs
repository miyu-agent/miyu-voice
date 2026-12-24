//! 施工 LV-79：开轮以前向打开场景的包要一张画面（`<notify>.look`）：要什么、回来的放进 `to` 的最前面、谁也不冒充主人、没有画面
//! 的几种照常开轮，记的是哪一种。

use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel, sync_channel};
use std::time::Duration;

use serde_json::{Value, json};
use voice_engine::Line;
use voice_hear::Confidence;

use super::{begin, calls, ended, hear, line, rig, started, text};
use crate::host::desk::{Desk, SPOKEN, SceneRequest, Shared, Work};
use crate::host::journal::Journal;
use crate::host::words::since::Kind;

struct Rig {
    core: miyu_ext::FakeCore,
    desk: Desk,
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
    let (work, queue) = channel();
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

    /// 开第 `round` 轮，回主人打的一条 `seq`。
    fn typed(&mut self, round: u64, seq: u64) {
        text(&mut self.desk, seq, Kind::Typed, true);
        begin(&mut self.desk, round, &[seq]);
    }
}

#[test]
fn the_picture_goes_first_and_belongs_to_nobody() {
    let mut rig = scene(true, || Ok(json!({"seq": 50})));
    text(&mut rig.desk, 5, Kind::Chat, false);
    begin(&mut rig.desk, 1, &[5]);
    assert!(rig.responds().is_empty(), "画面还没来");
    rig.carry();
    assert_eq!(
        rig.asked(),
        [json!({"name": "stage", "method": "look",
            "params": {"session": "live-1", "venue": "live:test"}})]
    );
    assert_eq!(rig.responds()[0]["to"], json!([50, 5]));
    assert_eq!(rig.got(), [json!({"seq": 50})]);
}

/// 等画面的时候被打断：画面回来也不开了。
#[test]
fn a_round_interrupted_while_it_waits_for_the_picture_is_not_started() {
    let mut rig = scene(true, || Ok(json!({"seq": 50})));
    rig.typed(1, 5);
    rig.desk.handle(Work::Interrupt { round: 1 });
    rig.carry();
    assert!(rig.responds().is_empty());
    assert!(rig.params("session.interrupt").is_empty());
}

/// 没说给得了画面的场景、关了场景以后：不要。
#[test]
fn a_scene_without_pictures_is_not_asked() {
    let mut rig = scene(false, || Ok(json!({"seq": 50})));
    rig.typed(1, 5);
    assert_eq!(rig.responds()[0]["to"], json!([5]));
    assert!(rig.asked().is_empty());

    let mut rig = scene(true, || Ok(json!({"seq": 50})));
    rig.desk.lost_scene();
    rig.desk.carry_out();
    rig.typed(1, 5);
    assert_eq!(rig.responds()[0]["to"], json!([5]));
    assert!(rig.asked().is_empty());
}

/// 说明是主人的：回的全是主人说的才说。认得不确定的、别人的、混了一条别人的都不说。
#[test]
fn only_a_round_that_answers_the_owner_alone_says_so() {
    let sure = |speaker| line(speaker, "看看这个。");
    let likely = Line {
        confidence: Confidence::Likely,
        ..sure("阿青")
    };
    for (lines, says) in [
        (vec![sure("阿青")], json!(true)),
        (vec![sure("阿青"), sure("#2")], Value::Null),
        (vec![likely], Value::Null),
    ] {
        let mut rig = scene(true, || Ok(json!({})));
        let many = u64::try_from(lines.len()).unwrap();
        for (n, line) in (1..).zip(lines) {
            hear(&mut rig.desk, n, line);
        }
        let ids: Vec<u64> = (1..=many).map(|n| SPOKEN + n).collect();
        begin(&mut rig.desk, 1, &ids);
        rig.carry();
        assert_eq!(rig.asked()[0]["params"]["owner"], says);
    }
    for (kind, owner, says) in [
        (Kind::Typed, true, json!(true)),
        (Kind::Paid, false, Value::Null),
    ] {
        let mut rig = scene(true, || Ok(json!({})));
        text(&mut rig.desk, 5, kind, owner);
        begin(&mut rig.desk, 1, &[5]);
        rig.carry();
        assert_eq!(rig.asked()[0]["params"]["owner"], says, "{kind:?}");
    }
}

/// 没有画面的几种都照常开轮，日志里分得开：现在没有、和上一张一样、报错。
#[test]
fn a_round_without_a_picture_starts_as_usual() {
    let run = |answer: Result<Value, Value>| {
        let mut rig = scene(true, move || answer.clone());
        rig.typed(1, 5);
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
    rig.typed(1, 5);
    let next = rig.queue.recv_timeout(Duration::from_secs(10)).unwrap();
    let waited = began.elapsed();
    assert!(
        waited >= Duration::from_millis(1_400) && waited < Duration::from_millis(1_950),
        "{waited:?}"
    );
    rig.desk.handle(next);
    assert_eq!(rig.responds()[0]["to"], json!([5]));
    assert!(rig.got()[0]["message"].is_string(), "{:?}", rig.got());
    super::push(&mut rig.desk, "live-1", started(99, &[5]));
    super::push(&mut rig.desk, "live-1", ended(99, "completed"));
    rig.typed(2, 6);
    rig.carry();
    assert_eq!(rig.responds()[1]["to"], json!([51, 6]));
}

/// 要回的都当过触发了：`to` 就是那一张，事实照带。
#[test]
fn a_round_from_facts_alone_answers_the_picture_with_its_facts() {
    let mut rig = scene(true, || Ok(json!({"seq": 50})));
    rig.typed(1, 5);
    rig.carry();
    super::push(&mut rig.desk, "live-1", started(99, &[50, 5]));
    super::push(&mut rig.desk, "live-1", ended(99, "error"));
    begin(&mut rig.desk, 2, &[5]);
    rig.carry();
    let respond = &rig.responds()[1];
    assert_eq!(respond["to"], json!([50]));
    let fact = respond["facts"][0]["text"].as_str().unwrap();
    assert!(fact.contains("1 typed message (msg=m5)"), "{fact}");
    assert!(respond.get("tail").is_none());
}
