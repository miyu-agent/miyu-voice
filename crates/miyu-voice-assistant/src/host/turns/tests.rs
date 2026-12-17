//! 事件到引擎消息的转换。事件的样子照 2026-12-15 在装好的核心（2026.12.1）上试出来的（实验目录 `lv5/probe/probe.log`）。

use serde_json::{Value, json};
use voice_engine::Thought;

use super::Turns;

mod voice;

const S: &str = "s1";

fn ev(kind: &str, seq: Option<u64>, turn: u64, body: Value) -> Value {
    let mut event = json!({"kind": kind, "seq": seq, "turn": turn});
    event["body"] = body;
    event
}

fn started(turn: u64, body: Value) -> Value {
    ev("turn.started", Some(turn), turn, body)
}

fn delta(turn: u64, body: Value) -> Value {
    ev("model.delta", None, turn, body)
}

fn feed(turns: &mut Turns, events: &[Value]) -> Vec<Thought> {
    events
        .iter()
        .flat_map(|event| turns.event(S, event))
        .collect()
}

fn following() -> Turns {
    let mut turns = Turns::default();
    turns.follow(S);
    turns
}

#[test]
fn a_whole_turn_becomes_started_text_tools_and_ended() {
    let mut turns = following();
    turns.expect(1, vec![3], true);
    let got = feed(
        &mut turns,
        &[
            started(4, json!({"trigger": 3, "triggers": [3]})),
            delta(4, json!({"seen": 4, "index": 0, "start": "reasoning"})),
            delta(4, json!({"seen": 4, "index": 0, "text": "想一想"})),
            delta(4, json!({"seen": 4, "index": 1, "start": "text"})),
            delta(4, json!({"seen": 4, "index": 1, "text": "好的，"})),
            delta(4, json!({"seen": 4, "index": 1, "text": "三点见。"})),
            delta(4, json!({"seen": 4, "index": 1, "end": true})),
            delta(
                4,
                json!({"seen": 4, "index": 2, "start": "tool_call", "name": "stay_silent"}),
            ),
            delta(4, json!({"seen": 4, "index": 2, "text": "{}"})),
            ev("message.assistant", Some(15), 4, json!({"seen": 4})),
            ev("tool.result", Some(16), 4, json!({"status": "ok"})),
            // 下一次模型响应的块编号从头数：0 号这回是正文。
            delta(4, json!({"seen": 16, "index": 0, "start": "text"})),
            delta(4, json!({"seen": 16, "index": 0, "text": "明天再聊！"})),
            ev("turn.ended", Some(17), 4, json!({"reason": "completed"})),
        ],
    );
    let text = |text: &str| Thought::Text {
        round: 1,
        text: text.to_string(),
    };
    assert_eq!(
        got,
        [
            Thought::Started { round: 1 },
            text("好的，"),
            text("三点见。"),
            Thought::ToolStarted { round: 1 },
            Thought::ToolReturned { round: 1 },
            text("明天再聊！"),
            Thought::Ended { round: 1 },
        ]
    );
}

/// 试出来的那一串：一轮在出字时并进一行，核心先结束这一轮（`seen` 19 比并进的 23 小），再另开一轮（`trigger` 23）回它。
/// 引擎这一轮不在中间结束，接着那一轮的字算同一轮，最后才结束。
#[test]
fn a_late_merge_continues_the_same_round_in_the_next_turn() {
    let mut turns = following();
    turns.expect(2, vec![18], true);
    let mut got = feed(&mut turns, &[started(19, json!({"triggers": [18]}))]);
    turns.expect(2, vec![22], false);
    got.extend(feed(
        &mut turns,
        &[
            ev("turn.joined", Some(23), 19, json!({"triggers": [22]})),
            delta(19, json!({"seen": 19, "index": 0, "start": "text"})),
            delta(19, json!({"seen": 19, "index": 0, "text": "我想想，嗯。"})),
            ev("message.assistant", Some(24), 19, json!({"seen": 19})),
            ev("turn.ended", Some(26), 19, json!({"reason": "completed"})),
        ],
    ));
    assert_eq!(
        got.last(),
        Some(&Thought::Text {
            round: 2,
            text: "我想想，嗯。".to_string()
        }),
        "the round must not end before the merged line is answered: {got:?}"
    );
    let rest = feed(
        &mut turns,
        &[
            started(27, json!({"trigger": 23})),
            delta(27, json!({"seen": 27, "index": 0, "start": "text"})),
            delta(
                27,
                json!({"seen": 27, "index": 0, "text": "两件事我都记下了。"}),
            ),
            ev("message.assistant", Some(28), 27, json!({"seen": 27})),
            ev("turn.ended", Some(30), 27, json!({"reason": "completed"})),
        ],
    );
    assert_eq!(
        rest,
        [
            Thought::Text {
                round: 2,
                text: "两件事我都记下了。".to_string()
            },
            Thought::Ended { round: 2 },
        ]
    );
    assert_eq!(turns.held(), (0, 0, 0));
}

/// 并进来的模型已经看到了（`seen` 不比它小），或者这一轮是被打断的：照常结束。
#[test]
fn a_merge_the_model_saw_or_an_interruption_ends_the_round() {
    for (seen, reason) in [(24, "completed"), (19, "interrupted")] {
        let mut turns = following();
        turns.expect(5, vec![18], true);
        let got = feed(
            &mut turns,
            &[
                started(19, json!({"triggers": [18]})),
                ev("turn.joined", Some(23), 19, json!({"triggers": [22]})),
                ev("message.assistant", Some(25), 19, json!({"seen": seen})),
                ev("turn.ended", Some(26), 19, json!({"reason": reason})),
            ],
        );
        assert_eq!(
            got,
            [Thought::Started { round: 5 }, Thought::Ended { round: 5 }],
            "{reason}"
        );
    }
}

#[test]
fn a_facts_only_turn_is_left_to_the_caller() {
    // 施工 LV-43（探针第 4 条）：只带 `trigger` 的一轮和别人开的一轮长得一样，这里不认（原来认最早登记的那一个）；调用者照开轮
    // 回应的 `events` 认了再 `adopt`，之后的事件照常换。
    let mut turns = following();
    assert!(feed(&mut turns, &[started(38, json!({"trigger": 37}))]).is_empty());
    assert!(!turns.running(38));
    turns.adopt(38, 3);
    let got = feed(
        &mut turns,
        &[ev(
            "turn.ended",
            Some(41),
            38,
            json!({"reason": "completed"}),
        )],
    );
    assert_eq!(got, [Thought::Ended { round: 3 }]);
    assert_eq!(turns.round_for(38), None, "结束了不再跟着");
}

/// 没登记的轮（别人开的）、别的会话、登记了又被拒掉的：都不交给引擎。
#[test]
fn turns_nobody_asked_for_are_ignored() {
    let mut turns = following();
    assert!(feed(&mut turns, &[started(4, json!({"triggers": [3]}))]).is_empty());
    assert!(
        feed(
            &mut turns,
            &[delta(4, json!({"index": 0, "start": "text"}))]
        )
        .is_empty()
    );
    turns.expect(1, vec![3], true);
    assert!(
        turns
            .event("s2", &started(9, json!({"triggers": [3]})))
            .is_empty()
    );
    turns.forget(1);
    assert!(feed(&mut turns, &[started(9, json!({"triggers": [3]}))]).is_empty());
    // 换了会话：以前登记的都不算。
    turns.expect(2, vec![5], true);
    turns.follow("s3");
    assert!(
        turns
            .event("s3", &started(6, json!({"triggers": [5]})))
            .is_empty()
    );
}

#[test]
fn what_it_keeps_is_bounded() {
    let mut turns = following();
    for n in 0..10_000 {
        turns.expect(n, vec![n], true);
        let turn = 100_000 + n;
        feed(
            &mut turns,
            &[
                started(turn, json!({"trigger": 1})),
                ev("turn.joined", Some(200_000 + n), turn, json!({})),
            ],
        );
    }
    let (pending, running, joined) = turns.held();
    assert!(
        pending <= 16 && running <= 8 && joined <= 64,
        "{:?}",
        turns.held()
    );
}
