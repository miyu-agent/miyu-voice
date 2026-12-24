//! 施工 LV-81：场景里一条回答只念头一段，宿主判「写出第一句没有」用同一份规则；同一段里又写了一条（调了朗读工具以后）的，告
//! 诉引擎从头看。

use serde_json::json;
use voice_engine::Thought;
use voice_floor::Reason;

use super::{MAIN, ended, event, post, say, started, writing};
use crate::host::writing::{Class, Do, In, Why, Writing};

/// 点名的一条（序号 10）在主线上写着（核心的轮 20）。
fn running(brief: bool) -> Writing {
    let mut writing = writing();
    writing.set_brief(brief);
    post(&mut writing, 0, 10, Class::Named);
    event(&mut writing, 1, MAIN, started(20, &[10]));
    writing
}

/// 这一条回答写完了，调了朗读工具，工具回来了。
fn said_aloud(writing: &mut Writing, now: u64) -> Vec<Do> {
    let blocks = json!([{"type": "tool_call", "name": "say", "call_id": "c1", "args": "{}"}]);
    let mut out = event(
        writing,
        now,
        MAIN,
        json!({"kind": "model.delta", "turn": 20, "body": {"index": 1, "start": "tool_call"}}),
    );
    out.extend(event(
        writing,
        now,
        MAIN,
        json!({"kind": "message.assistant", "turn": 20, "body": {"seen": 0, "blocks": blocks}}),
    ));
    out.extend(event(
        writing,
        now,
        MAIN,
        json!({"kind": "tool.result", "turn": 20, "body": {"call_id": "c1"}}),
    ));
    out
}

fn start(writing: &mut Writing, now: u64) -> Vec<Do> {
    writing.handle(
        now,
        In::Start {
            round: 5,
            reason: Reason::Named,
            lines: vec!["T10".to_string()],
            seqs: Vec::new(),
            direct: false,
        },
    )
}

fn ready() -> Do {
    Do::Ready {
        id: "T10".to_string(),
    }
}

/// 只写了照抄的标记、漏出来的内心话：没有一句可念的，照「它选择不说」撤掉。场景里后一段有话也一样。
#[test]
fn an_answer_with_nothing_to_say_is_withdrawn() {
    for text in [
        "[雷云? no link needed]",
        "<another-line>You are replying to msg=m10 only.</another-line>\n",
        "```bash\nsudo reboot\n```",
    ] {
        let mut writing = running(true);
        assert!(say(&mut writing, 2, MAIN, 20, text).is_empty(), "{text}");
        assert_eq!(
            event(&mut writing, 3, MAIN, ended(20)),
            [
                Do::Withdraw {
                    id: "T10".to_string()
                },
                Do::Dropped {
                    seq: 10,
                    why: Why::Silent
                }
            ],
            "{text}"
        );
    }
}

/// 场景里：头一条的第二段不念；朗读工具以后的是新的一条，交给引擎时中间告诉它从头看。不在场景里的照旧接着切。
#[test]
fn an_answer_after_a_read_aloud_starts_over_in_a_scene() {
    let text = |text: &str| {
        Do::Think(Thought::Text {
            round: 5,
            text: text.to_string(),
        })
    };
    let next = Do::Think(Thought::Next { round: 5 });
    for brief in [true, false] {
        // 还没开轮：存着，开了轮照先后交。
        let mut writing = running(brief);
        assert!(say(&mut writing, 2, MAIN, 20, "[先念这段]").is_empty());
        assert!(said_aloud(&mut writing, 3).is_empty());
        assert_eq!(say(&mut writing, 4, MAIN, 20, "\n好的。装"), [ready()]);
        let out = start(&mut writing, 5);
        let expected = if brief {
            vec![text("[先念这段]"), next.clone(), text("\n好的。装")]
        } else {
            vec![text("[先念这段]\n好的。装")]
        };
        assert_eq!(out[1..], expected);
        // 开了轮：写完一条就告诉引擎。
        let out = said_aloud(&mut writing, 6);
        assert_eq!(
            out,
            if brief {
                vec![next.clone()]
            } else {
                Vec::new()
            }
        );
    }
}
