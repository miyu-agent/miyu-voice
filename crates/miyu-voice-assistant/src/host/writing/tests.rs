//! 在写的回答的测试（施工 LV-37）：每一行状态机的转移至少一条（施工单「结果」里对上）。这里是共用的造事件的小函数和一条
//! 小的；分派、只有主线（施工 LV-60）、主人说的轮打断让出场的、让出场、到头、让它停、外来的轮各在 `tests/` 下一个文件。

mod ask;
mod brief;
mod claim;
mod crowd;
mod dispatch;
mod foreign;
mod interleave;
mod joined;
mod links;
mod look;
mod one_line;
mod outside;
mod over;
mod preempt;
mod stop;
mod yields;

use serde_json::{Value, json};

use super::{Class, Do, In, Limits, Text, Writing, heard};

pub(super) const MAIN: &str = "main";

/// 有了主线的。
/// 测分派用的：`busy` 的上限放到 8（施工 LV-47 起默认 3，排着的测试要五六条文字）；测上限的用 [`with`] 和默认的。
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

/// 序号 `seq` 的一条文字：平台编号 `m<seq>`。
pub(super) fn text(seq: u64, class: Class) -> Text {
    Text {
        seq,
        class,
        msg: Some(format!("m{seq}")),
    }
}

/// 交一条文字（收下了的），场控当场请写（施工 LV-70：原来一交来就写；主人自己打的不用请），交回要做的事。
pub(super) fn post(writing: &mut Writing, now: u64, seq: u64, class: Class) -> Vec<Do> {
    let mut out = arrive(writing, now, seq, class);
    if class != Class::Owner {
        out.extend(invite(writing, now, &[seq]));
    }
    out
}

/// 交一条文字（收下了的），场控还没请写。
pub(super) fn arrive(writing: &mut Writing, now: u64, seq: u64, class: Class) -> Vec<Do> {
    match writing.text(now, text(seq, class)) {
        Ok(out) => out,
        Err(refused) => panic!("text {seq} refused: {refused:?}"),
    }
}

/// 场控请写这几条。
pub(super) fn invite(writing: &mut Writing, now: u64, seqs: &[u64]) -> Vec<Do> {
    let ids = seqs.iter().map(|seq| format!("T{seq}")).collect();
    writing.handle(now, In::Invite { ids })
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

/// 主线缓存（施工 LV-37）记的是推来的外部身份的人话的平台编号，开轮时填「只回这几条」；别的事件不记。
#[test]
fn the_cache_keeps_the_platform_number_of_a_pushed_message_and_nothing_else() {
    let mut cache = heard::Cache::new(2);
    cache.push(&user(4, "你好", "live:u1"));
    cache.push(&started(5, &[4]));
    cache.push(&typed(6, "放首歌"));
    assert_eq!(cache.get(4), Some("m4"));
    assert_eq!(cache.get(5), None);
    assert_eq!(cache.get(6), None, "没有平台编号的不记");
    cache.push(&user(7, "二", "live:u2"));
    cache.push(&user(8, "三", "live:u3"));
    assert_eq!(cache.get(4), None, "满了丢最早的");
    assert_eq!((cache.get(7), cache.get(8)), (Some("m7"), Some("m8")));
}
