//! 假的核心：一个会话、一次跑一轮。开轮照先后排着；一轮有时出几句话、有时调几批工具再说、有时不说、有时一直没动静；打断的当
//! 场停。

use std::collections::{BTreeSet, VecDeque};

use serde_json::{Value, json};

use super::fakes::Rng;
use crate::host::writing::{Ask, Class};

/// 一次开轮。
#[derive(Debug, Clone)]
pub(super) struct Request {
    pub(super) job: u64,
    pub(super) to: Vec<u64>,
    pub(super) ask: Ask,
    /// 带的事实在会话里的序号：没有 `to` 的一轮照它认（开轮的回应的 `events` 里有它）。
    pub(super) facts: u64,
    /// 回的文字：`to` 里的，加上收回以前写过的（只写在「只回这几条」里）。
    pub(super) texts: Vec<u64>,
}

impl Request {
    /// 场控请来的文字（主人自己打的不算）。
    pub(super) fn invited_text(&self) -> bool {
        matches!(self.ask, Ask::Text(class) if class != Class::Owner)
    }
}

/// 在跑的一轮。
#[derive(Debug, Clone)]
pub(super) struct Turn {
    pub(super) id: u64,
    pub(super) request: Request,
    /// 调过工具了（让出场）。
    pub(super) yielded: bool,
}

/// 假的核心。
#[derive(Default)]
pub(super) struct FakeCore {
    seq: u64,
    queue: VecDeque<Request>,
    /// 当过触发的（真的核心回 `already_answered`）。
    answered: BTreeSet<u64>,
    pub(super) running: Option<Turn>,
    pub(super) yields: usize,
}

impl FakeCore {
    /// 会话里的下一个序号。
    pub(super) fn next(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// 开轮；`to` 里有当过触发的不收，交回收下没有。
    pub(super) fn respond(&mut self, request: Request) -> bool {
        if request.to.iter().any(|seq| self.answered.contains(seq)) {
            return false;
        }
        self.answered.extend(&request.to);
        self.queue.push_back(request);
        true
    }

    /// 没有在跑的就开下一轮：交回这一轮要推的事件和各自隔多久（毫秒，从现在起）。
    pub(super) fn start_next(&mut self, rng: &mut Rng) -> Vec<(u64, Value)> {
        if self.running.is_some() {
            return Vec::new();
        }
        let Some(request) = self.queue.pop_front() else {
            return Vec::new();
        };
        let id = self.next();
        let body = if request.to.is_empty() {
            json!({"trigger": request.facts})
        } else {
            json!({"trigger": request.to.last(), "triggers": request.to})
        };
        let mut out = vec![(
            0,
            json!({"kind": "turn.started", "seq": id, "turn": id, "body": body}),
        )];
        self.running = Some(Turn {
            id,
            request,
            yielded: false,
        });
        let mut at = rng.range(200, 4_000);
        let ended = |at: u64| {
            (
                at,
                json!({"kind": "turn.ended", "seq": id + 1_000_000, "turn": id, "body": {"reason": "completed"}}),
            )
        };
        let text = |at: &mut u64, rng: &mut Rng, out: &mut Vec<(u64, Value)>| {
            out.push((
                *at,
                json!({"kind": "model.delta", "turn": id, "body": {"index": 0, "start": "text"}}),
            ));
            for _ in 0..rng.range(1, 4) {
                let words = "说".repeat(usize::try_from(rng.range(2, 20)).unwrap_or(2));
                out.push((
                    *at,
                    json!({"kind": "model.delta", "turn": id, "body": {"index": 0, "text": format!("{words}。")}}),
                ));
                *at += rng.range(10, 1_500);
            }
        };
        match rng.range(0, 99) {
            0..=64 => {
                text(&mut at, rng, &mut out);
                out.push(ended(at));
            }
            // 不说。
            65..=76 => out.push(ended(at)),
            // 调工具：先说一句或者不说，几批，最后多半再说。
            77..=94 => {
                if rng.chance(50) {
                    text(&mut at, rng, &mut out);
                }
                for _ in 0..rng.range(1, 6) {
                    out.push((at, json!({"kind": "model.delta", "turn": id, "body": {"index": 1, "start": "tool_call"}})));
                    out.push((at, json!({"kind": "message.assistant", "turn": id, "body": {"seen": 0, "blocks": [{"type": "tool_call", "name": "history"}]}})));
                    at += rng.range(200, 9_000);
                    out.push((
                        at,
                        json!({"kind": "tool.result", "turn": id, "body": {"call_id": "c1"}}),
                    ));
                    if rng.chance(30) {
                        text(&mut at, rng, &mut out);
                    }
                }
                if rng.chance(80) {
                    text(&mut at, rng, &mut out);
                }
                out.push(ended(at));
            }
            // 很久没动静：宿主 60 秒就收住；主人直接说的不收，等核心自己五分钟以后报错。
            _ => out.push(ended(300_000)),
        }
        out
    }

    /// 推出去一条事件：记下让出场，结束了的不再算在跑。交回这条还算不算数（打断了的那一轮剩下的不推）。
    pub(super) fn push(&mut self, event: &Value) -> bool {
        let Some(turn) = self
            .running
            .as_mut()
            .filter(|turn| event["turn"] == turn.id)
        else {
            return false;
        };
        if event["kind"] == "message.assistant" && !std::mem::replace(&mut turn.yielded, true) {
            self.yields += 1;
        }
        if event["kind"] == "turn.ended" {
            self.running = None;
        }
        true
    }

    /// 打断在跑的那一轮：交回要推的结束。没有在跑的什么都不做。
    pub(super) fn interrupt(&mut self) -> Option<Value> {
        let turn = self.running.take()?;
        Some(
            json!({"kind": "turn.ended", "seq": turn.id + 1_000_000, "turn": turn.id, "body": {"reason": "interrupted"}}),
        )
    }
}
