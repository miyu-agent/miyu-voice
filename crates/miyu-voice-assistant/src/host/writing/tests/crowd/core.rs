//! 假的核心：一个会话、一次跑一轮。开轮照先后排着；一轮有时出几句话、有时调几批工具再说、有时不说、有时一直没动静；打断的当
//! 场停。

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde_json::{Value, json};

use super::fakes::Rng;
use crate::host::writing::{Ask, Class};

/// 一次开轮。
#[derive(Debug, Clone)]
pub(super) struct Request {
    pub(super) job: u64,
    /// 场控的哪一轮。
    pub(super) round: Option<u64>,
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
    /// 有工具在跑。
    tool: bool,
    /// 在路上的这一次请求看到了会话里的第几号为止（施工 LV-83）。
    seen: u64,
    /// 并进来还没看到的（`turn.joined` 的序号）。
    joined: Option<u64>,
}

impl Turn {
    /// 在调工具，或者调过了、在接着写。
    pub(super) fn working(&self) -> bool {
        self.tool || self.yielded
    }
}

/// 这一轮怎么写。为并进来的那一句另开的常常选择不说（施工 LV-83：退路）。
fn roll(follow_on: bool, rng: &mut Rng) -> u64 {
    if follow_on && rng.chance(40) {
        70
    } else {
        rng.range(0, 99)
    }
}

/// 假的核心。
#[derive(Default)]
pub(super) struct FakeCore {
    seq: u64,
    queue: VecDeque<Request>,
    /// 当过触发的（真的核心回 `already_answered`）。
    pub(super) answered: BTreeSet<u64>,
    pub(super) running: Option<Turn>,
    pub(super) yields: usize,
    /// 另开一轮回并进来的那几条：哪件活、`turn.joined` 的序号。
    next: Option<(Request, u64)>,
    /// 写过的每一句（开头的数）：哪件活写的、那一次请求看到了会话里的第几号为止。
    pub(super) written: BTreeMap<u64, (u64, u64)>,
    sentences: u64,
    /// 并进去的几条，各是会话里的第几号记下的。
    pub(super) joined_at: BTreeMap<u64, u64>,
    pub(super) joins: usize,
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
        let next = self.next.take();
        let Some((request, joined)) = next
            .map(|(request, seq)| (request, Some(seq)))
            .or_else(|| Some((self.queue.pop_front()?, None)))
        else {
            return Vec::new();
        };
        let id = self.next();
        let body = if let Some(seq) = joined {
            json!({"trigger": seq})
        } else if request.to.is_empty() {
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
            tool: false,
            seen: id,
            joined: None,
        });
        let sentences = &mut self.sentences;
        let mut at = rng.range(200, 4_000);
        let ended = |at: u64| {
            (
                at,
                json!({"kind": "turn.ended", "seq": id + 1_000_000, "turn": id, "body": {"reason": "completed"}}),
            )
        };
        let answered = |at: u64, blocks: Value| {
            (
                at,
                json!({"kind": "message.assistant", "turn": id, "body": {"seen": 0, "blocks": blocks}}),
            )
        };
        let mut text = |at: &mut u64, rng: &mut Rng, out: &mut Vec<(u64, Value)>| {
            out.push((
                *at,
                json!({"kind": "model.delta", "turn": id, "body": {"index": 0, "start": "text"}}),
            ));
            for _ in 0..rng.range(1, 4) {
                *sentences += 1;
                let more = "说".repeat(usize::try_from(rng.range(2, 20)).unwrap_or(2));
                let words = format!("{sentences}{more}");
                out.push((
                    *at,
                    json!({"kind": "model.delta", "turn": id, "body": {"index": 0, "text": format!("{words}。")}}),
                ));
                *at += rng.range(10, 1_500);
            }
        };
        match roll(joined.is_some(), rng) {
            0..=64 => {
                text(&mut at, rng, &mut out);
                out.push(answered(at, json!([])));
                out.push(ended(at));
            }
            // 不说。
            65..=76 => {
                out.push(answered(at, json!([])));
                out.push(ended(at));
            }
            // 调工具：先说一句或者不说，几批，最后多半再说。
            77..=94 => {
                if rng.chance(50) {
                    text(&mut at, rng, &mut out);
                }
                for _ in 0..rng.range(1, 6) {
                    out.push((at, json!({"kind": "model.delta", "turn": id, "body": {"index": 1, "start": "tool_call"}})));
                    let name = if rng.chance(20) { "say" } else { "history" };
                    out.push(answered(at, json!([{"type": "tool_call", "name": name}])));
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
                out.push(answered(at, json!([])));
                out.push(ended(at));
            }
            // 很久没动静：宿主 60 秒就收住；主人直接说的不收，等核心自己五分钟以后报错。
            _ => out.push(ended(300_000)),
        }
        out
    }

    /// 并进在跑的一轮（没有在跑的就照平常排着开）：交回要推的 `turn.joined`。下一次请求听到它；那一轮没有下一次请求了，结束以后
    /// 另开一轮。
    pub(super) fn join(&mut self, request: Request) -> Option<Value> {
        self.answered.extend(&request.to);
        self.joins += 1;
        let seq = self.next();
        self.joined_at
            .extend(request.to.iter().map(|line| (*line, seq)));
        let Some(turn) = self.running.as_mut() else {
            self.queue.push_back(request);
            return None;
        };
        turn.joined = Some(seq);
        Some(
            json!({"kind": "turn.joined", "seq": seq, "turn": turn.id, "body": {"triggers": request.to}}),
        )
    }

    /// 推出去一条事件：记下让出场，结束了的不再算在跑。交回这条还算不算数（打断了的那一轮剩下的不推）。
    pub(super) fn push(&mut self, event: &mut Value) -> bool {
        let Some(turn) = self
            .running
            .as_mut()
            .filter(|turn| event["turn"] == turn.id)
        else {
            return false;
        };
        match event["kind"].as_str() {
            Some("message.assistant") => {
                let tool = &event["body"]["blocks"][0]["name"];
                if *tool == "history" && !std::mem::replace(&mut turn.yielded, true) {
                    self.yields += 1;
                }
                event["body"]["seen"] = json!(turn.seen);
            }
            // 工具回来，下一次请求看到这时会话里的全部。
            Some("tool.result") => {
                turn.joined = None;
                turn.tool = false;
                turn.seen = self.seq;
            }
            Some("model.delta") => {
                turn.tool |= event["body"]["start"] == "tool_call";
                let words = event["body"]["text"].as_str().unwrap_or_default();
                if let Ok(tag) = words.trim_end_matches(['说', '。']).parse() {
                    self.written.insert(tag, (turn.request.job, turn.seen));
                }
            }
            Some("turn.ended") => {
                let turn = self.running.take();
                if let Some(turn) = turn
                    && let Some(seq) = turn.joined
                {
                    self.next = Some((turn.request, seq));
                }
            }
            _ => {}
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
