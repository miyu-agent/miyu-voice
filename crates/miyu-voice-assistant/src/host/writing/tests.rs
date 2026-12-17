//! 在写的回答的测试（施工 LV-37）：每一行状态机的转移至少一条（施工单「结果」里对上）。这里是共用的造事件的小函数和几条
//! 小的；分派、支线、让出场、到头、让它停、外来的轮各在 `tests/` 下一个文件。

mod claim;
mod dispatch;
mod foreign;
mod interleave;
mod lanes;
mod outside;
mod over;
mod stop;
mod yields;

use serde_json::{Value, json};

use super::{Class, Do, In, Limits, Text, Writing, heard};

pub(super) const MAIN: &str = "main";

/// 有了主线的。
/// 测线的规则用的：上限放到 8（施工 LV-47 起默认 3，几条线同时写的测试要五六条文字）；测上限的用 [`with`] 和默认的。
pub(super) fn writing() -> Writing {
    with(Limits {
        busy: 8,
        ..Limits::default()
    })
}

pub(super) fn with(limits: Limits) -> Writing {
    let mut writing = Writing::new(limits);
    let out = writing.handle(
        0,
        In::Switch {
            main: Some(MAIN.to_string()),
        },
    );
    assert!(out.is_empty(), "{out:?}");
    writing
}

/// 序号 `seq` 的一条文字：身份 `live:u<seq>`，平台编号 `m<seq>`。
pub(super) fn text(seq: u64, class: Class) -> Text {
    Text {
        seq,
        class,
        content: format!("第{seq}条弹幕"),
        name: format!("观众{seq}"),
        external: Some(format!("live:u{seq}")),
        msg: Some(format!("m{seq}")),
    }
}

/// 交一条文字，交回要做的事（收下了的）。
pub(super) fn post(writing: &mut Writing, now: u64, seq: u64, class: Class) -> Vec<Do> {
    match writing.text(now, text(seq, class)) {
        Ok(out) => out,
        Err(refused) => panic!("text {seq} refused: {refused:?}"),
    }
}

pub(super) fn event(writing: &mut Writing, now: u64, session: &str, event: Value) -> Vec<Do> {
    writing.handle(
        now,
        In::Event {
            session: session.to_string(),
            event,
        },
    )
}

/// 主线里的一条旁听人话（别的包记的样子，探针第 6 条）。
pub(super) fn user(seq: u64, text: &str, external: &str) -> Value {
    json!({"kind": "message.user", "seq": seq, "cause": "c",
           "by": {"kind": "external", "id": external, "role": "member", "venue": "live:test"},
           "body": {"blocks": [{"type": "text", "text": text}],
                    "venue": {"ambient": true, "msg": format!("m{seq}"), "name": format!("观众{seq}")}}})
}

/// 主线里人的头代主人说的一句（施工 LV-51：外来的轮的 `trigger` 是它的才算「主人」）：外部身份带 `owner`，没有 `venue`。
pub(super) fn typed(seq: u64, text: &str) -> Value {
    json!({"kind": "message.user", "seq": seq, "cause": "h",
           "by": {"kind": "external", "venue": "live:test", "id": "live:owner", "owner": true, "role": "member"},
           "body": {"blocks": [{"type": "text", "text": text}]}})
}

/// 核心的一轮开始了：`turn` 是它的序号，`triggers` 是开它的几条（空的是只有事实的）。
pub(super) fn started(turn: u64, triggers: &[u64]) -> Value {
    let mut body = json!({"triggers": triggers});
    if let Some(first) = triggers.first() {
        body["trigger"] = json!(first);
    }
    json!({"kind": "turn.started", "seq": turn, "turn": turn, "body": body})
}

/// 只带事实（或者一句不旁听的话）开的一轮：只有 `trigger`，没有 `triggers`（探针第 4 条）。
pub(super) fn started_by(turn: u64, trigger: u64) -> Value {
    json!({"kind": "turn.started", "seq": turn, "turn": turn, "body": {"trigger": trigger}})
}

/// 这一轮出了一段正文（每次都是一个新的正文块）。
pub(super) fn say(
    writing: &mut Writing,
    now: u64,
    session: &str,
    turn: u64,
    text: &str,
) -> Vec<Do> {
    let mut out = event(
        writing,
        now,
        session,
        json!({"kind": "model.delta", "turn": turn, "body": {"index": 0, "start": "text"}}),
    );
    out.extend(event(
        writing,
        now,
        session,
        json!({"kind": "model.delta", "turn": turn, "body": {"index": 0, "text": text}}),
    ));
    out
}

/// 这一轮调了一批工具：工具开始（`tool_call` 块），这次回答完，工具回来。
pub(super) fn tool(writing: &mut Writing, now: u64, session: &str, turn: u64) -> Vec<Do> {
    let mut out = event(
        writing,
        now,
        session,
        json!({"kind": "model.delta", "turn": turn, "body": {"index": 1, "start": "tool_call"}}),
    );
    out.extend(event(
        writing,
        now,
        session,
        json!({"kind": "message.assistant", "turn": turn, "body": {"seen": 0, "blocks": []}}),
    ));
    out.extend(event(
        writing,
        now,
        session,
        json!({"kind": "tool.result", "turn": turn, "body": {"call_id": "c1"}}),
    ));
    out
}

pub(super) fn ended(turn: u64) -> Value {
    json!({"kind": "turn.ended", "seq": turn + 50, "turn": turn, "body": {"reason": "completed"}})
}

/// 要做的事里第一件开轮的：(活, 会话, to)。
pub(super) fn respond(out: &[Do]) -> Option<(u64, String, Vec<u64>)> {
    out.iter().find_map(|todo| match todo {
        Do::Respond {
            job, session, to, ..
        } => Some((*job, session.clone(), to.clone())),
        _ => None,
    })
}

/// 把一件分叉的活一路做到开轮：分叉点 `upto`，抄进去的依次是 `first`、`first+1`……；交回支线的开轮。
pub(super) fn open_lane(
    writing: &mut Writing,
    now: u64,
    job: u64,
    lane: &str,
    upto: u64,
    first: u64,
) -> Vec<Do> {
    let out = writing.handle(
        now,
        In::Forked {
            job,
            lane: lane.to_string(),
            upto,
        },
    );
    assert!(
        out.contains(&Do::Subscribe {
            job,
            lane: lane.to_string(),
            after: upto
        }),
        "{out:?}"
    );
    let out = writing.handle(now, In::Subscribed { job, ok: true });
    let lines = out.iter().find_map(|todo| match todo {
        Do::Copy { lines, .. } => Some(lines.clone()),
        _ => None,
    });
    let Some(lines) = lines else {
        return out;
    };
    let pairs = lines
        .iter()
        .zip(first..)
        .map(|(line, at)| (line.seq, at))
        .collect();
    writing.handle(now, In::Copied { job, pairs })
}

#[test]
fn a_line_is_read_from_a_pushed_message_and_other_events_are_not() {
    let line = heard::Line::from_event(&user(4, "你好", "live:u1"));
    assert_eq!(
        line,
        Some(heard::Line {
            seq: 4,
            text: "你好".to_string(),
            external: "live:u1".to_string(),
            name: Some("观众4".to_string()),
            msg: Some("m4".to_string()),
        })
    );
    assert_eq!(heard::Line::from_event(&started(5, &[4])), None);
}

#[test]
fn what_goes_back_to_the_main_line_is_cut_into_lines_of_at_most_1365_characters() {
    let short = vec!["第一句。".to_string(), "第二句。".to_string()];
    assert_eq!(heard::split(&short, 1_365), ["第一句。第二句。"]);
    let long = vec!["长".repeat(1_400), "尾巴。".to_string()];
    let lines = heard::split(&long, 1_365);
    assert_eq!(
        lines
            .iter()
            .map(|line| line.chars().count())
            .collect::<Vec<_>>(),
        [1_365, 38]
    );
    // 接上下一句会超的另起一行。
    let two = vec!["甲".repeat(1_000), "乙".repeat(500)];
    assert_eq!(
        heard::split(&two, 1_365)
            .iter()
            .map(|line| line.chars().count())
            .collect::<Vec<_>>(),
        [1_000, 500]
    );
    assert!(heard::split(&["  ".to_string()], 1_365).is_empty());
}
