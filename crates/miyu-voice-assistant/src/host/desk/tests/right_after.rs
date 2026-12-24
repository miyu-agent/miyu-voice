//! 施工 LV-84：场景里，一轮回的话都只是接着 AI 说的，当前情况换成「可能是对观众说的」；有一句叫了它的照旧。不在场景里不变。

use std::sync::Arc;
use std::sync::mpsc::sync_channel;

use serde_json::{Value, json};
use voice_engine::Line;
use voice_floor::{Reason, To};

use super::{calls, line, push, rig, start};
use crate::host::desk::{Desk, SceneRequest, Shared, Work};

const VIEWERS: &str = "<turn-note>阿青 spoke right after you did, perhaps to the viewers and not to you. Calling stay_silent keeps you silent this turn.</turn-note>";
const TO_YOU: &str = "<turn-note>阿青 just spoke to you.</turn-note>";

/// 一句话为什么判成那样。
#[derive(Clone, Copy)]
enum Said {
    /// 只是接着 AI 说的。
    After,
    /// 叫了名字，或者按着「对它说」（引擎交来的一样）。
    Called,
    /// 不确定是对谁说的。
    Unsure,
}
use Said::{After, Called, Unsure};

struct Rig {
    core: miyu_ext::FakeCore,
    desk: Desk,
    shared: Arc<Shared>,
    session: &'static str,
}

impl Rig {
    /// 听到了这几句（行号从 `L1` 起），`scene`：在场景里。
    fn new(scene: bool, said: &[Said]) -> Rig {
        let (core, client, _) = rig();
        let (mut desk, shared, _) = super::desk(&client);
        desk.handle(Work::Open);
        if scene {
            let (reply, opened) = sync_channel(1);
            let request = SceneRequest {
                on: true,
                venue: "live:test".to_string(),
                session: "live-1".to_string(),
                owner: "live:owner".to_string(),
                notify: None,
                from: Some("live".to_string()),
                banned: Vec::new(),
                look: false,
            };
            desk.handle(Work::Scene { request, reply });
            opened.try_recv().unwrap().unwrap();
        }
        for (at, said) in said.iter().enumerate() {
            let unsure = matches!(said, Unsure);
            desk.handle(Work::Record {
                id: format!("L{}", at + 1),
                line: Line {
                    to: if unsure { To::Unsure } else { To::Ai },
                    reply: matches!(said, After),
                    ..line("阿青", "这个按钮在右边。")
                },
            });
        }
        Rig {
            core,
            desk,
            shared,
            session: if scene { "live-1" } else { "s1" },
        }
    }

    fn start(&mut self, round: u64, lines: &[&str]) {
        let start = start(round, Reason::Addressed, lines);
        self.desk.handle(Work::Start(start));
    }

    fn merge(&mut self, line: &str) {
        self.desk.handle(Work::Merge {
            round: 1,
            lines: vec![line.to_string()],
            quiet: true,
        });
    }

    fn push(&mut self, event: Value) {
        push(&mut self.desk, &self.shared, self.session, event);
    }

    /// 核心开了第 `turn` 轮，回的是 `trigger`。
    fn turn(&mut self, turn: u64, trigger: u64) {
        self.push(json!({"kind": "turn.started", "seq": turn, "turn": turn,
            "body": {"trigger": trigger, "triggers": [trigger]}}));
    }

    fn ended(&mut self, turn: u64, reason: &str) {
        self.push(json!({"kind": "turn.ended", "seq": turn + 1, "turn": turn,
            "body": {"reason": reason}}));
    }

    /// 每一次开轮的 `to` 和当前情况。
    fn asked(&self) -> Vec<(Value, String)> {
        calls(&self.core)
            .into_iter()
            .filter(|(name, _)| name == "session.respond")
            .map(|(_, params)| {
                let tail = params["tail"].as_str().unwrap_or_default().to_string();
                (params["to"].clone(), tail)
            })
            .collect()
    }
}

/// 开一轮回这几句，当前情况是哪一句。
fn note(scene: bool, said: &[Said]) -> String {
    let mut rig = Rig::new(scene, said);
    let lines: Vec<String> = (1..=said.len()).map(|at| format!("L{at}")).collect();
    rig.start(1, &lines.iter().map(String::as_str).collect::<Vec<_>>());
    let asked = rig.asked();
    assert_eq!(asked.len(), 1);
    asked[0].1.clone()
}

#[test]
fn in_a_scene_words_right_after_the_ai_may_be_for_the_viewers() {
    assert_eq!(note(true, &[After]), VIEWERS);
    assert_eq!(note(true, &[After, After]), VIEWERS);
    // 拿不准的一句不算叫了它。
    assert_eq!(note(true, &[Unsure, After]), VIEWERS);
}

#[test]
fn a_round_with_one_line_that_called_the_ai_is_spoken_to_it() {
    assert_eq!(note(true, &[Called]), TO_YOU);
    assert_eq!(note(true, &[Called, After]), TO_YOU);
    assert_eq!(note(true, &[After, Called]), TO_YOU);
}

#[test]
fn outside_a_scene_words_right_after_the_ai_are_still_for_it() {
    assert_eq!(note(false, &[After]), TO_YOU);
    assert_eq!(note(false, &[After, After]), TO_YOU);
    assert_eq!(note(false, &[Called]), TO_YOU);
}

/// 施工 LV-83 重来的一轮照它回的全部几句算：前一句当过触发，不在 `to` 里，也算。
#[test]
fn a_round_started_over_counts_every_line_it_answers() {
    let again = |said: [Said; 2]| {
        let mut rig = Rig::new(true, &said);
        rig.start(1, &["L1"]);
        rig.turn(20, 10);
        rig.merge("L2");
        rig.desk.handle(Work::Cancel { round: 1 });
        rig.desk.handle(Work::Over {
            round: 1,
            cut: true,
        });
        rig.ended(20, "interrupted");
        rig.start(2, &["L1", "L2"]);
        let asked = rig.asked();
        assert_eq!(asked.len(), 2);
        assert_eq!(asked[1].0, json!([11]));
        asked[1].1.clone()
    };
    assert_eq!(again([After, After]), VIEWERS);
    assert_eq!(again([Called, After]), TO_YOU);
    assert_eq!(again([After, Called]), TO_YOU);
}

/// 还在等主线、没去写的一轮又来了一句：去写的时候一起回，照两句算。
#[test]
fn a_line_that_joins_a_waiting_round_counts_too() {
    let joined = |said: [Said; 2]| {
        let mut rig = Rig::new(true, &said);
        // 别人开的一轮占着主线。
        rig.turn(20, 5);
        rig.start(1, &["L1"]);
        rig.merge("L2");
        assert!(rig.asked().is_empty(), "主线还占着");
        rig.ended(20, "completed");
        let asked = rig.asked();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].0, json!([10, 11]));
        asked[0].1.clone()
    };
    assert_eq!(joined([After, After]), VIEWERS);
    assert_eq!(joined([After, Called]), TO_YOU);
}
