//! 五条保证（`promises`）、开轮带什么和怎么结束（`rounds`）、随机的一整场（`random`）。

mod promises;
pub(crate) mod random;
mod rounds;

use serde_json::{Value, json};

use super::{Do, Open, Respond, Rounds, Tell};

const MAIN: &str = "main";

/// 拿着钟的 [`Rounds`]，已经有会话了。
struct Stage {
    rounds: Rounds,
    now: u64,
    /// 在路上的那一次开轮、并进：回来以前什么都不会交进来。
    asked: Option<Respond>,
}

impl Stage {
    fn new() -> Stage {
        let mut stage = Stage {
            rounds: Rounds::default(),
            now: 1_000,
            asked: None,
        };
        assert_eq!(stage.on(|one| one.switch(Some(MAIN.into()))), []);
        stage
    }

    fn on(&mut self, event: impl FnOnce(&mut Rounds)) -> Vec<Do> {
        assert_eq!(self.asked, None, "先回了话再说");
        let out = self.rounds.at(self.now, event);
        let calls = out.iter().rposition(|one| matches!(one, Do::Respond(_)));
        assert!(calls.is_none_or(|at| at + 1 == out.len()), "{out:?}");
        if let Some(Do::Respond(respond)) = out.last() {
            self.asked = Some(respond.clone());
        }
        out
    }

    fn push(&mut self, event: &Value) -> Vec<Do> {
        self.on(|one| one.pushed(MAIN, event))
    }

    /// 核心推来几条。
    fn pushes(&mut self, events: &[Value]) -> Vec<Do> {
        let mut out = Vec::new();
        for event in events {
            out.extend(self.push(event));
        }
        out
    }

    /// 开第 `round` 轮、画面没有：交回它的那一次 `session.respond`。
    fn asks(&mut self, round: u64, seqs: &[u64]) -> Vec<Do> {
        self.on(|one| one.open(open(round, seqs)));
        self.on(|one| one.looked(round, None))
    }

    /// 在路上的那一次回来了。
    fn answers(&mut self, events: &[u64]) -> Vec<Do> {
        let asked = self.asked.take().unwrap();
        self.on(|one| one.responded(&asked, Some(events.to_vec())))
    }

    /// 核心没有收下。
    fn refuses(&mut self) -> Vec<Do> {
        let asked = self.asked.take().unwrap();
        self.on(|one| one.responded(&asked, None))
    }

    /// 第 `round` 轮照 `seqs` 开了，核心的轮是 `turn`。
    fn runs(&mut self, round: u64, seqs: &[u64], turn: u64) {
        assert_eq!(self.asks(round, seqs), [respond(round, seqs)]);
        assert_eq!(self.answers(&[turn]), []);
        assert_eq!(self.push(&started(turn, seqs)), []);
    }
}

fn open(round: u64, seqs: &[u64]) -> Open {
    Open {
        round,
        lines: seqs.to_vec(),
        note: "note".into(),
        tail: true,
        direct: false,
    }
}

/// 照 `to` 开轮，带着那一句。
fn respond(round: u64, to: &[u64]) -> Do {
    Do::Respond(Respond {
        tail: Some("note".into()),
        ..call(round, to)
    })
}

/// 把 `seq` 并进去，编号是 `id`。
fn joins(round: u64, id: u64, seq: u64) -> Do {
    Do::Respond(Respond {
        join: Some(id),
        ..call(round, &[seq])
    })
}

fn call(round: u64, to: &[u64]) -> Respond {
    Respond {
        round,
        session: MAIN.into(),
        to: to.to_vec(),
        ..Respond::default()
    }
}

fn stop(round: u64) -> Do {
    Do::Interrupt {
        round,
        session: MAIN.into(),
    }
}

fn tell(round: u64, tell: Tell) -> Do {
    Do::Tell { round, tell }
}

fn text(round: u64, text: &str) -> Do {
    tell(round, Tell::Text(text.into()))
}

fn joined(round: u64, id: u64, joined: bool) -> Do {
    tell(round, Tell::Joined { id, joined })
}

fn foreign(round: u64, seq: u64, owner: bool) -> Do {
    tell(round, Tell::Foreign { seq, owner })
}

// ---- 核心推来的事件 ----

/// `turn` 由旁听记下的几条开了。
fn started(turn: u64, seqs: &[u64]) -> Value {
    let body = json!({"trigger": seqs.last(), "triggers": seqs});
    json!({"kind": "turn.started", "seq": turn, "turn": turn, "body": body})
}

/// `turn` 由一件别的事开了：子代理的回报、打的字、一块事实、并进去得晚的。
fn started_by(turn: u64, trigger: u64) -> Value {
    json!({"kind": "turn.started", "seq": turn, "turn": turn, "body": {"trigger": trigger}})
}

fn into(turn: u64, seq: u64, seqs: &[u64]) -> Value {
    json!({"kind": "turn.joined", "seq": seq, "turn": turn, "body": {"triggers": seqs}})
}

/// 写出了一段字。
fn writes(turn: u64, text: &str) -> [Value; 2] {
    let delta = |body: Value| json!({"kind": "model.delta", "turn": turn, "body": body});
    [
        delta(json!({"index": 0, "start": "text"})),
        delta(json!({"index": 0, "text": text})),
    ]
}

/// 一次请求写完了：看到了哪里为止、调了哪几个工具。
fn wrote(turn: u64, seen: u64, tools: &[&str]) -> Value {
    let block = |name: &&str| {
        let args = json!({"text": "念这一句"}).to_string();
        json!({"type": "tool_call", "name": name, "call_id": name, "args": args})
    };
    let blocks: Vec<Value> = tools.iter().map(block).collect();
    json!({"kind": "message.assistant", "turn": turn, "body": {"seen": seen, "blocks": blocks}})
}

fn returned(turn: u64, tool: &str) -> Value {
    json!({"kind": "tool.result", "turn": turn, "body": {"call_id": tool}})
}

fn ended(turn: u64, reason: &str) -> Value {
    ended_by(turn, reason, "module")
}

fn ended_by(turn: u64, reason: &str, by: &str) -> Value {
    json!({"kind": "turn.ended", "turn": turn, "by": {"kind": by}, "body": {"reason": reason}})
}
