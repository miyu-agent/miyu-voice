//! 施工 LV-76：说到一半被人打断、那个人说了话：旧的一轮听到了哪里、后面没说出来的、打断它的那几行，都在模型写下一轮以前进会话；
//! 下一轮回的是那几行，用新的那一句当前情况；字幕的 `round` 带旧的那一轮的几条文字。

use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use voice_engine::{Brain, Heard, Line, Thought};
use voice_floor::{Reason, Start, To};

use super::{Recorder, calls, line, post, push, rig, start};
use crate::host::desk::{Desk, Shared, TalkBrain, Work};
use crate::host::journal::Journal;
use crate::host::writing::Class;

const CUT_OFF: &str = "<turn-note>You were cut off before you finished, and people have spoken since. Calling stay_silent keeps you silent this turn.</turn-note>";

struct Rig {
    core: miyu_ext::FakeCore,
    desk: Desk,
    shared: Arc<Shared>,
    recorder: Arc<Recorder>,
    brain: TalkBrain,
    queue: Receiver<Work>,
    dropped: Arc<Mutex<Vec<Value>>>,
}

/// 普通的一条（序号 5）写出了几句，场控开了第 1 轮在说；`ended`：核心那一轮（20）写完了。
fn speaking(ended: bool) -> Rig {
    let (core, client, _) = rig();
    let (mut desk, shared, recorder) = super::desk(&client);
    let dropped = Arc::new(Mutex::new(Vec::new()));
    let keep = Arc::clone(&dropped);
    let _ = shared
        .notice
        .set(Box::new(move |event| keep.lock().unwrap().push(event)));
    let (work, queue) = sync_channel(16);
    let brain = TalkBrain::new(work, Arc::new(Journal::new(None)), Arc::clone(&shared));
    desk.handle(Work::Open);
    post(&mut desk, &shared, 5, Class::Plain);
    let mut rig = Rig {
        core,
        desk,
        shared,
        recorder,
        brain,
        queue,
        dropped,
    };
    rig.turn(20, 5);
    rig.push(json!({"kind": "model.delta", "turn": 20, "body": {"index": 0, "start": "text"}}));
    for text in ["先选甲这个盘。", "再点一下安装。最后重启。"] {
        rig.push(json!({"kind": "model.delta", "turn": 20, "body": {"index": 0, "text": text}}));
    }
    if ended {
        rig.push(
            json!({"kind": "turn.ended", "seq": 30, "turn": 20, "body": {"reason": "completed"}}),
        );
    }
    rig.brain.start(&start(1, Reason::Plain, &["T5"]));
    rig.carry();
    rig
}

impl Rig {
    fn push(&mut self, event: Value) {
        push(&mut self.desk, &self.shared, "s1", event);
    }

    /// 核心照 `trigger` 开了第 `turn` 轮。
    fn turn(&mut self, turn: u64, trigger: u64) {
        self.push(json!({"kind": "turn.started", "seq": turn, "turn": turn,
            "body": {"trigger": trigger, "triggers": [trigger]}}));
    }

    /// 引擎排的事照先后做掉。
    fn carry(&mut self) {
        while let Ok(next) = self.queue.try_recv() {
            self.desk.handle(next);
        }
    }

    /// 有人打断了第 1 轮，说了一句：引擎照先后告诉头脑。
    fn cut(&mut self) {
        self.brain.record(&Line {
            to: To::Unsure,
            ..line("阿青", "不对，是乙不是甲。")
        });
        let heard = Heard {
            done: vec!["先选甲这个盘。".to_string()],
            cut: Some("再点".to_string()),
        };
        self.brain.interrupt(1, &heard);
        self.brain.unsaid(1, &["最后重启。".to_string()]);
        self.brain.start(&Start {
            cut: Some(1),
            ..start(2, Reason::CutOff, &["L1"])
        });
        self.carry();
    }

    /// 记话、记事实、开轮，照先后；开头两块（开会话记的）和文字那一轮不算。
    fn told(&self) -> Vec<(String, Value)> {
        calls(&self.core)
            .into_iter()
            .skip_while(|(method, _)| method != "session.respond")
            .skip(1)
            .filter(|(method, _)| {
                matches!(
                    method.as_str(),
                    "session.send" | "session.note" | "session.respond" | "session.interrupt"
                )
            })
            .collect()
    }
}

fn methods(told: &[(String, Value)]) -> Vec<&str> {
    told.iter().map(|(method, _)| method.as_str()).collect()
}

/// 旧的那一轮早就写完了（平时多半这样）：那句话、听到了哪里、没说出来的，再是开轮。
#[test]
fn everything_is_in_the_session_before_the_next_round_is_written() {
    let mut rig = speaking(true);
    rig.cut();
    let told = rig.told();
    assert_eq!(
        methods(&told),
        [
            "session.send",
            "session.note",
            "session.note",
            "session.respond"
        ],
        "{told:?}"
    );
    assert_eq!(
        told[1].1["facts"][0]["text"],
        "The person cut in while you were speaking. They heard your reply up to: \u{201c}先选甲这个盘。再点\u{201d} The rest was not read aloud."
    );
    assert_eq!(
        told[2].1["facts"][0]["text"],
        "These sentences were prepared but not spoken: \u{201c}最后重启。\u{201d}"
    );
    assert_eq!(
        told[3].1,
        json!({"session": "s1", "to": [10], "tail": CUT_OFF})
    );
    // 直播包照旧认得回的是谁。
    assert_eq!(rig.shared.seqs_of(1), [5]);
    assert_eq!(rig.shared.seqs_of(2), [5]);

    // 它选择不说：正常收尾。那一条说过一部分，不推 `dropped`。
    rig.turn(40, 10);
    rig.push(json!({"kind": "turn.ended", "seq": 41, "turn": 40, "body": {"reason": "completed"}}));
    assert_eq!(
        rig.recorder.lock().unwrap().last(),
        Some(&Thought::Ended { round: 2 })
    );
    assert!(rig.dropped.lock().unwrap().is_empty());
}

/// 旧的那一轮还在写：打断它，等它停下、事实记好了再开轮；等着的时候那个人又对 AI 说了一句，开轮时一起回。
#[test]
fn the_next_round_waits_until_the_old_turn_has_stopped() {
    let mut rig = speaking(false);
    rig.cut();
    assert_eq!(
        methods(&rig.told()),
        ["session.send", "session.interrupt"],
        "主线还忙"
    );
    rig.brain.record(&line("阿青", "小满，你重新说。"));
    rig.brain.merge(2, &["L2".to_string()], true);
    rig.carry();
    rig.push(
        json!({"kind": "turn.ended", "seq": 30, "turn": 20, "body": {"reason": "interrupted"}}),
    );
    let told = rig.told();
    assert_eq!(
        methods(&told)[2..],
        [
            "session.send",
            "session.note",
            "session.note",
            "session.respond"
        ],
        "{told:?}"
    );
    // 头一句不是直接对它说的：不担保是主人直接说的。
    assert_eq!(
        told[5].1,
        json!({"session": "s1", "to": [10, 11], "tail": CUT_OFF})
    );
    assert!(rig.dropped.lock().unwrap().is_empty());
}

/// 施工 LV-83：人对 AI 说了一句，AI 还没出声他又说了一句。宿主说重来；引擎收住旧的一轮、另开一轮回两行：打断核心那一轮，等
/// 它停下，先记「没说出来」，再去写，回的是第二句（第一句当过触发了），写明是谁在对它说。
#[test]
fn a_second_line_before_the_first_sound_is_answered_together_with_the_first() {
    let (core, client, _) = rig();
    let (desk, shared, recorder) = super::desk(&client);
    let (work, queue) = sync_channel(16);
    let brain = TalkBrain::new(work, Arc::new(Journal::new(None)), Arc::clone(&shared));
    let mut rig = Rig {
        core,
        desk,
        shared,
        recorder,
        brain,
        queue,
        dropped: Arc::default(),
    };
    rig.desk.handle(Work::Open);
    rig.brain.record(&line("阿青", "你怎么看不见屏幕呢？"));
    rig.brain.start(&start(1, Reason::Addressed, &["L1"]));
    rig.carry();
    rig.turn(20, 10);
    rig.push(json!({"kind": "model.delta", "turn": 20, "body": {"index": 0, "start": "text"}}));
    rig.push(
        json!({"kind": "model.delta", "turn": 20, "body": {"index": 0, "text": "画面进不来。"}}),
    );
    rig.brain.record(&line("阿青", "我不是给你开了工具吗？"));
    rig.brain.merge(1, &["L2".to_string()], true);
    rig.carry();
    let how = voice_floor::Took::Restart;
    assert_eq!(
        rig.recorder.lock().unwrap().last(),
        Some(&Thought::Took { round: 1, how })
    );
    // 引擎照先后告诉头脑的。
    rig.brain.cancel(1);
    rig.brain.unsaid(1, &["画面进不来。".to_string()]);
    rig.carry();
    rig.desk.handle(Work::Over {
        round: 1,
        cut: true,
    });
    rig.brain.start(&start(2, Reason::Addressed, &["L1", "L2"]));
    rig.carry();
    assert_eq!(
        methods(&rig.told()),
        ["session.send", "session.interrupt"],
        "核心那一轮还没停下"
    );
    rig.push(
        json!({"kind": "turn.ended", "seq": 30, "turn": 20, "body": {"reason": "interrupted"}}),
    );
    let told = rig.told();
    assert_eq!(
        methods(&told)[2..],
        ["session.note", "session.respond"],
        "{told:?}"
    );
    assert_eq!(
        told[2].1["facts"][0]["text"],
        "These sentences were prepared but not spoken: \u{201c}画面进不来。\u{201d}"
    );
    assert_eq!(told[3].1["to"], json!([11]));
    assert!(told[3].1["tail"].is_string(), "{told:?}");
}
