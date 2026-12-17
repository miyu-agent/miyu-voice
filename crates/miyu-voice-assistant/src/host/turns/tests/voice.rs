//! 施工 LV-12：朗读工具交出的语音。事件的样子照 2026-12-16 在装好的核心上试出来的（实验目录 `lv12v/probe/say-events.jsonl`）：
//! 字在 `message.assistant` 的 `tool_call` 块的 `args`（JSON 字符串）里，语音在 `tool.result` 的 `sent` 里。

use serde_json::{Value, json};
use voice_engine::Thought;

use super::{S, ev, feed, following, started};
use crate::host::turns::Sent;

const BLOB: &str = "sha256:360da68b1627793efd0c53140edd9dffe9515e3e17b67249322d8fb349195de7";

fn asked(turn: u64, call: &str, args: &str) -> Value {
    ev(
        "message.assistant",
        Some(15),
        turn,
        json!({"blocks": [{"args": args, "call_id": call, "name": "say", "type": "tool_call"}], "seen": 14}),
    )
}

fn result(turn: u64, call: &str, sent: &Value) -> Value {
    ev(
        "tool.result",
        Some(17),
        turn,
        json!({"blocks": [{"text": "Spoken (1.8 s).", "type": "text"}], "call_id": call, "end_turn": true,
               "sent": sent, "status": "ok"}),
    )
}

fn voice() -> Value {
    json!([{"blob": BLOB, "duration_ms": 1800, "media_type": "audio/wav", "name": "say-360da68b1627.wav", "voice": true}])
}

/// 跟着的一轮里，语音连同那次调用的 `text` 记下来；结果照旧交「工具回来了」；取走一次就没有了。
#[test]
fn a_voice_in_a_followed_round_is_kept_with_its_text() {
    let mut turns = following();
    turns.expect(1, vec![2], true);
    let thoughts = feed(
        &mut turns,
        &[
            started(3, json!({"trigger": 2, "triggers": [2]})),
            asked(3, "c1", r#"{"text": "大家好，欢迎来到直播间。"}"#),
            result(3, "c1", &voice()),
        ],
    );
    assert_eq!(
        thoughts,
        [
            Thought::Started { round: 1 },
            Thought::ToolReturned { round: 1 }
        ]
    );
    assert_eq!(
        turns.take_voices(),
        [Sent {
            round: 1,
            blob: BLOB.to_string(),
            text: "大家好，欢迎来到直播间。".to_string(),
        }]
    );
    assert!(turns.take_voices().is_empty());
}

/// 拿不到参数（对不上 `call_id`、参数不是 JSON）的，文字是空的，照样记下。
#[test]
fn a_voice_without_its_arguments_has_no_text() {
    let mut turns = following();
    turns.expect(1, vec![2], true);
    feed(
        &mut turns,
        &[
            started(3, json!({"trigger": 2, "triggers": [2]})),
            asked(3, "c1", "not json"),
            result(3, "c1", &voice()),
            result(3, "c9", &voice()),
        ],
    );
    let texts: Vec<String> = turns
        .take_voices()
        .into_iter()
        .map(|sent| sent.text)
        .collect();
    assert_eq!(texts, ["", ""]);
}

/// 第 7 条：别的轮（没跟着的）、别的会话的、没有语音的（图片、`file_only` 什么都不交）不管。
#[test]
fn voices_outside_the_followed_round_are_ignored() {
    let mut turns = following();
    turns.expect(1, vec![2], true);
    feed(
        &mut turns,
        &[started(3, json!({"trigger": 2, "triggers": [2]}))],
    );
    feed(&mut turns, &[result(9, "c1", &voice())]);
    turns.event("s2", &result(3, "c1", &voice()));
    let image = json!([{"blob": BLOB, "media_type": "image/png", "width": 1, "height": 1}]);
    feed(
        &mut turns,
        &[result(3, "c1", &image), result(3, "c2", &Value::Null)],
    );
    assert!(turns.take_voices().is_empty());
    let _ = S;
}
