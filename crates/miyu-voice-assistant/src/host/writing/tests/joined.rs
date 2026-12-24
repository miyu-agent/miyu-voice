//! 施工 LV-83：正有一轮在跑时人又对 AI 说了一句，怎么接由这里定。还没出声、没有在调工具的重来（场控打断、另开一轮，回的行带
//! 全，以前当过触发的不再放进 `to`）；在调工具的并进去，工具不停，以前写好没出声的等着换；不是人说话开的排在后面。

mod tool;

use serde_json::{Value, json};
use voice_engine::Thought;
use voice_floor::{Reason, Took};

use super::{MAIN, ended, event, respond, say, started, started_by, text as post_text, writing};
use crate::host::writing::{Class, Do, Fact, In, Over, Writing};

fn ok(job: u64) -> In {
    In::Responded {
        job,
        ok: true,
        events: Vec::new(),
    }
}

/// 场控因为主人的声音开的一轮。
fn start(writing: &mut Writing, now: u64, round: u64, seqs: &[u64]) -> Vec<Do> {
    writing.handle(
        now,
        In::Start {
            round,
            reason: Reason::Addressed,
            lines: seqs.iter().map(|seq| format!("L{seq}")).collect(),
            seqs: seqs.to_vec(),
            direct: true,
        },
    )
}

/// 主人说的一句（序号 30）开了场控的第 1 轮，核心的第 32 轮在写。
fn running() -> Writing {
    let mut writing = writing();
    start(&mut writing, 0, 1, &[30]);
    writing.handle(1, ok(1));
    event(&mut writing, 2, MAIN, started(32, &[30]));
    writing
}

/// 又说了一句（序号 `seq`）；`quiet`：第 `round` 轮还没出声。
fn merge(writing: &mut Writing, now: u64, round: u64, seq: u64, quiet: bool) -> Vec<Do> {
    writing.handle(
        now,
        In::Merge {
            round,
            seqs: vec![seq],
            direct: true,
            quiet,
        },
    )
}

/// 核心记下并进来了。
fn joined(writing: &mut Writing, now: u64, turn: u64, seq: u64, line: u64) -> Vec<Do> {
    let joined =
        json!({"kind": "turn.joined", "seq": seq, "turn": turn, "body": {"triggers": [line]}});
    event(writing, now, MAIN, joined)
}

/// 一次请求写完了，看到了 `seen` 为止的；`tool` 是调的工具。
fn answered(writing: &mut Writing, now: u64, turn: u64, seen: u64, tool: Option<&str>) -> Vec<Do> {
    let blocks: Vec<Value> = tool
        .iter()
        .map(|name| json!({"type": "tool_call", "name": name, "call_id": "c1", "args": "{}"}))
        .collect();
    let body = json!({"seen": seen, "blocks": blocks});
    let answer = json!({"kind": "message.assistant", "turn": turn, "body": body});
    event(writing, now, MAIN, answer)
}

/// 开始调工具（一次请求写到最后）。
fn calls(writing: &mut Writing, now: u64, turn: u64, seen: u64, tool: &str) -> Vec<Do> {
    let call =
        json!({"kind": "model.delta", "turn": turn, "body": {"index": 1, "start": "tool_call"}});
    let mut out = event(writing, now, MAIN, call);
    out.extend(answered(writing, now, turn, seen, Some(tool)));
    out
}

/// 工具回来了。
fn returned(writing: &mut Writing, now: u64, turn: u64) -> Vec<Do> {
    let result = json!({"kind": "tool.result", "turn": turn, "body": {"call_id": "c1"}});
    event(writing, now, MAIN, result)
}

fn took(round: u64, how: Took) -> Do {
    Do::Think(Thought::Took { round, how })
}

fn revised(round: u64, keep: bool) -> Do {
    Do::Think(Thought::Revised { round, keep })
}

fn text(round: u64, text: &str) -> Do {
    let text = text.to_string();
    Do::Think(Thought::Text { round, text })
}

fn over(round: u64) -> Do {
    Do::Think(Thought::Ended { round })
}

fn unit(id: &str) -> [Do; 2] {
    let follow = Do::Follow {
        id: id.to_string(),
        class: Class::Owner,
    };
    [follow, Do::Ready { id: id.to_string() }]
}

fn interrupts(out: &[Do]) -> usize {
    let is = |todo: &&Do| matches!(todo, Do::Interrupt { .. });
    out.iter().filter(is).count()
}

/// 场控照「重来」做的几件事：旧的收住、没说出来的、另开一轮。
fn restart(writing: &mut Writing, now: u64, old: u64, unsaid: &str, seqs: &[u64]) -> Vec<Do> {
    let mut out = Vec::new();
    if !unsaid.is_empty() {
        let texts = vec![unsaid.to_string()];
        out.extend(writing.handle(now, In::Unsaid { round: old, texts }));
    }
    let how = Over::Cancelled;
    out.extend(writing.handle(now, In::Over { round: old, how }));
    out.extend(start(writing, now, old + 1, seqs));
    out
}

fn interrupted(turn: u64) -> Value {
    json!({"kind": "turn.ended", "seq": turn + 50, "turn": turn, "body": {"reason": "interrupted"}})
}

/// 截图那个经过：第二句来了，第一轮还在写：打断它，写好没播的记「没说出来」，马上去写，回的是第二句（第一句当过触发了）。不
/// 等第一轮写完。旧的一轮晚到的字不要。
#[test]
fn a_second_line_stops_the_first_reply_and_asks_again_at_once() {
    let mut writing = running();
    let half = "画面进不来。";
    assert_eq!(say(&mut writing, 5, MAIN, 32, half), [text(1, half)]);
    assert_eq!(
        merge(&mut writing, 6, 1, 33, true),
        [took(1, Took::Restart)]
    );
    let out = restart(&mut writing, 7, 1, half, &[30, 33]);
    assert_eq!(interrupts(&out), 1, "{out:?}");
    assert!(respond(&out).is_none(), "核心那一轮还没停下");
    assert!(say(&mut writing, 8, MAIN, 32, "我这边看不到。").is_empty());
    let out = event(&mut writing, 9, MAIN, interrupted(32));
    assert_eq!(out[0], Do::Note(Fact::Unsaid(vec![half.to_string()])));
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![33])));
    writing.handle(10, ok(2));
    let begun = event(&mut writing, 11, MAIN, started(40, &[33]));
    assert_eq!(begun, [Do::Think(Thought::Started { round: 2 })]);
    assert_eq!(
        say(&mut writing, 12, MAIN, 40, "看到了。"),
        [text(2, "看到了。")]
    );
    assert_eq!(event(&mut writing, 13, MAIN, ended(40)), [over(2)]);
}

/// 连着三句：一次次重来，每次只把没当过触发的放进 `to`。第二次重来时第一次的还没去写，两句一起回。
#[test]
fn every_further_line_is_answered_together_with_the_ones_not_asked_yet() {
    let mut writing = running();
    merge(&mut writing, 6, 1, 33, true);
    restart(&mut writing, 7, 1, "", &[30, 33]);
    // 核心还没停下，第 2 轮在等：第三句开轮时一起回，不用重来。
    assert_eq!(
        merge(&mut writing, 8, 2, 34, true),
        [took(2, Took::In), revised(2, true)]
    );
    let out = event(&mut writing, 9, MAIN, interrupted(32));
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![33, 34])));
    writing.handle(10, ok(2));
    event(&mut writing, 11, MAIN, started(40, &[33, 34]));
    assert_eq!(
        merge(&mut writing, 12, 2, 41, true),
        [took(2, Took::Restart)]
    );
    restart(&mut writing, 13, 2, "", &[30, 33, 34, 41]);
    let out = event(&mut writing, 14, MAIN, interrupted(40));
    assert_eq!(respond(&out), Some((3, MAIN.to_string(), vec![41])));
}

/// 打断和写完撞在一起：第一轮刚写完、还没出声，不用打断，照样重来；开轮的请求还在路上的，打断它，没开成的不再开（第
/// 一句没有当过触发，一起回）。
#[test]
fn a_reply_that_is_just_finished_or_just_starting_starts_over_too() {
    let mut writing = running();
    say(&mut writing, 5, MAIN, 32, "画面进不来。");
    event(&mut writing, 6, MAIN, ended(32));
    assert_eq!(
        merge(&mut writing, 7, 1, 33, true),
        [took(1, Took::Restart)]
    );
    let out = restart(&mut writing, 8, 1, "画面进不来。", &[30, 33]);
    assert_eq!(interrupts(&out), 0, "{out:?}");
    assert!(matches!(out[0], Do::Note(Fact::Unsaid(_))), "{out:?}");
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![33])));

    let mut writing = writing_started();
    assert_eq!(
        merge(&mut writing, 1, 1, 33, true),
        [took(1, Took::Restart)]
    );
    let out = restart(&mut writing, 2, 1, "", &[30, 33]);
    assert_eq!(interrupts(&out), 1);
    let out = writing.handle(
        3,
        In::Responded {
            job: 1,
            ok: false,
            events: Vec::new(),
        },
    );
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![30, 33])));
}

/// 重来的那一轮还在路上，「让它停」先到了：以前当过触发的还记着，不拿核心一定不收的去问。换了会话才忘。
#[test]
fn hush_does_not_forget_what_has_been_asked() {
    let mut writing = running();
    merge(&mut writing, 6, 1, 33, true);
    let how = Over::Cancelled;
    writing.handle(7, In::Over { round: 1, how });
    writing.handle(8, In::Hush);
    let out = start(&mut writing, 9, 2, &[30, 33]);
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![33])));
}

/// 开轮的请求发出去了，还没回。
fn writing_started() -> Writing {
    let mut writing = writing();
    assert!(respond(&start(&mut writing, 0, 1, &[30])).is_some());
    writing
}

/// 不是人说话开的（主人自己打的字）还没出声：不重来，播完再说。已经出声的：还在写的照旧并进去、接着念；写完了的排在后面。那
/// 一轮不在了的重来，不丢话。
#[test]
fn other_rounds_are_not_started_over() {
    let mut writing = writing();
    writing.text(0, post_text(10, Class::Owner)).unwrap();
    writing.handle(1, ok(1));
    event(&mut writing, 2, MAIN, started(20, &[10]));
    say(&mut writing, 3, MAIN, 20, "好的。马");
    writing.handle(
        4,
        In::Start {
            round: 1,
            reason: Reason::Owner,
            lines: vec!["T10".to_string()],
            seqs: vec![10],
            direct: false,
        },
    );
    assert_eq!(merge(&mut writing, 5, 1, 33, true), [took(1, Took::Later)]);

    let mut writing = running();
    say(&mut writing, 3, MAIN, 32, "第一句。");
    let out = merge(&mut writing, 4, 1, 33, false);
    assert_eq!(out[0], took(1, Took::In));
    joined(&mut writing, 5, 32, 34, 33);
    assert_eq!(
        say(&mut writing, 6, MAIN, 32, "第二句。"),
        [text(1, "第二句。")]
    );
    answered(&mut writing, 7, 32, 32, None);
    assert!(event(&mut writing, 8, MAIN, ended(32)).is_empty());
    event(&mut writing, 9, MAIN, started_by(40, 34));
    assert_eq!(
        say(&mut writing, 10, MAIN, 40, "第三句。"),
        [text(1, "第三句。")]
    );
    assert_eq!(event(&mut writing, 11, MAIN, ended(40)), [over(1)]);
    assert_eq!(
        merge(&mut writing, 12, 1, 44, false),
        [took(1, Took::Later)]
    );
    assert_eq!(
        merge(&mut writing, 13, 9, 45, true),
        [took(9, Took::Restart)]
    );
}
