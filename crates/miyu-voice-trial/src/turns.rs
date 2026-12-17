//! 会话推来的事件变成引擎要的头脑事件（施工 LV-5 第二节乙）：这一轮开始了、出了一段字（只要正文块的）、开始用工具、
//! 工具回来了、这一轮结束了。
//!
//! 核心的一轮（`turn`，值是那一轮 `turn.started` 的序号）和引擎的一轮（`round`）对上的办法：开始一轮、并进以前先登记
//! 「等哪几行开的轮」（[`Turns::expect`]），核心推来 `turn.started` 时照它的 `triggers` 认是哪一轮；只有事实、没有行的
//! 轮（`turn.started` 只带 `trigger`）认最早登记的那一个（[`Turns::expect_facts`]）。核心的 `turn.started` 可能比
//! `session.respond` 的回应先到，所以登记在调用以前。
//!
//! 并进来得晚的：模型那一步已经在出字（`message.assistant` 的 `seen` 比 `turn.joined` 的序号小），核心先把这一轮结束，
//! 再另开一轮回并进来的那几行（`turn.started` 的 `trigger` 是 `turn.joined` 的序号；2026-12-15 在装好的 2026.12.1 上试出来的）。
//! 这时不把前一轮的结束交给引擎，接着的那一轮算同一个 `round`，它结束时才交。
//!
//! 朗读工具交出的语音（施工 LV-12，2026-12-16 在装好的 2026.12.1 上看到的样子）：在 `tool.result` 的 `body.sent` 里，
//! `{"blob", "media_type", "voice": true, "duration_ms"?, "name"?}`；要念的字只在前面 `message.assistant` 的 `tool_call` 块的
//! `args`（JSON 字符串）里，照 `call_id` 对上。属于跟着的一轮的记下来（[`Turns::take_voices`]），由调用者取回 blob 交给引擎；
//! 别的轮的、没有语音的不管。

use std::collections::{HashMap, VecDeque};

use serde_json::Value;
use voice_engine::Thought;

/// 登记着、还没认上的轮最多几个。
const PENDING_MAX: usize = 16;
/// 同时跟着的核心的轮最多几个（正常只有一个）。
const RUNNING_MAX: usize = 8;
/// 等接着那一轮的 `turn.joined` 最多记几个。
const JOINED_MAX: usize = 64;
/// 一次模型响应里记几个块的种类。
const BLOCKS_MAX: usize = 64;
/// 一轮里记几次朗读工具的字（`call_id` → `text`）。
const SAYS_MAX: usize = 16;
/// 等着取回的语音最多几段。
const VOICES_MAX: usize = 8;

/// 朗读工具交出的一段语音（施工 LV-12）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    /// 引擎的哪一轮。
    pub round: u64,
    /// 语音的 blob。
    pub blob: String,
    /// 那次调用的 `text` 参数；拿不到的是空的。
    pub text: String,
}

/// 等哪一个 `turn.started`。
#[derive(Debug, Clone, PartialEq, Eq)]
enum Expect {
    /// 由这几行（`message.user` 的序号）开的。
    Lines(Vec<u64>),
    /// 只有事实。
    Facts,
}

#[derive(Debug)]
struct Pending {
    round: u64,
    expect: Expect,
    /// 引擎开始的一轮（交「开始了」）；并进的不是。
    fresh: bool,
}

/// 跟着的一个核心的轮。
#[derive(Debug)]
struct Running {
    turn: u64,
    round: u64,
    /// 模型请求看到的最后一个序号（`message.assistant` 的 `seen`）。
    seen: u64,
    /// 这次模型响应里各块的种类（`model.delta` 的 `index` → `start`）。
    blocks: HashMap<u64, String>,
    /// 并进这一轮的 `turn.joined` 的序号。
    joined: Vec<u64>,
    /// 这一轮朗读工具的字：`call_id` 和 `text`（施工 LV-12）。
    says: VecDeque<(String, String)>,
}

/// 跟着一个会话的轮。
#[derive(Debug, Default)]
pub struct Turns {
    session: Option<String>,
    pending: VecDeque<Pending>,
    running: VecDeque<Running>,
    /// `turn.joined` 的序号 → 引擎的哪一轮，等接着回它们的那一轮。
    joined: VecDeque<(u64, u64)>,
    /// 朗读工具交出、还没取走的语音。
    voices: VecDeque<Sent>,
}

impl Turns {
    /// 换成跟着 `session`（开了、重开了会话）：以前记的都丢掉。
    pub fn follow(&mut self, session: &str) {
        *self = Turns {
            session: Some(session.to_string()),
            ..Turns::default()
        };
    }

    /// 引擎开始了一轮或者往一轮里并进几行：调 `session.respond` 以前登记，`seqs` 是 `to` 里的序号。`fresh` 是引擎新开的
    /// 一轮（认上以后交「开始了」）。
    pub fn expect(&mut self, round: u64, seqs: Vec<u64>, fresh: bool) {
        self.push(Pending {
            round,
            expect: Expect::Lines(seqs),
            fresh,
        });
    }

    /// 引擎开始了一轮，没有行可回，只有事实。
    pub fn expect_facts(&mut self, round: u64) {
        self.push(Pending {
            round,
            expect: Expect::Facts,
            fresh: true,
        });
    }

    /// `session.respond` 被拒了：登记的不等了。
    pub fn forget(&mut self, round: u64) {
        self.pending.retain(|pending| pending.round != round);
    }

    fn push(&mut self, pending: Pending) {
        self.pending.push_back(pending);
        while self.pending.len() > PENDING_MAX {
            self.pending.pop_front();
        }
    }

    /// 核心推来的一条事件（`event` 推送的 `session`、`event`）：交回要交给引擎的头脑事件。别的会话的、认不上的轮的，
    /// 交回空的。
    pub fn event(&mut self, session: &str, event: &Value) -> Vec<Thought> {
        if self.session.as_deref() != Some(session) {
            return Vec::new();
        }
        let body = &event["body"];
        let turn = event["turn"].as_u64();
        match (event["kind"].as_str(), turn) {
            (Some("turn.started"), Some(turn)) => self.started(turn, body),
            (Some("model.delta"), Some(turn)) => self.delta(turn, body),
            (Some("message.assistant"), Some(turn)) => {
                if let Some(running) = self.running_mut(turn) {
                    running.seen = running.seen.max(body["seen"].as_u64().unwrap_or(0));
                    running.blocks.clear();
                    remember_says(running, body);
                }
                Vec::new()
            }
            (Some("tool.result"), Some(turn)) => {
                let round = self.round_of(turn);
                if let Some(round) = round {
                    self.voice(turn, round, body);
                }
                round
                    .map(|round| Thought::ToolReturned { round })
                    .into_iter()
                    .collect()
            }
            (Some("turn.joined"), Some(turn)) => {
                // 并进了正在跑的这一轮：为它登记的不用再等新的一轮。
                let triggers: Vec<u64> = body["triggers"]
                    .as_array()
                    .map(|seqs| seqs.iter().filter_map(Value::as_u64).collect())
                    .unwrap_or_default();
                self.pending.retain(|pending| match &pending.expect {
                    Expect::Lines(seqs) => !seqs.iter().any(|seq| triggers.contains(seq)),
                    Expect::Facts => true,
                });
                if let (Some(seq), Some(running)) = (event["seq"].as_u64(), self.running_mut(turn))
                {
                    running.joined.push(seq);
                    let round = running.round;
                    self.joined.push_back((seq, round));
                    while self.joined.len() > JOINED_MAX {
                        self.joined.pop_front();
                    }
                }
                Vec::new()
            }
            (Some("turn.ended"), Some(turn)) => self.ended(turn, body),
            _ => Vec::new(),
        }
    }

    fn started(&mut self, turn: u64, body: &Value) -> Vec<Thought> {
        let triggers: Vec<u64> = body["triggers"]
            .as_array()
            .map(|seqs| seqs.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        let trigger = body["trigger"].as_u64();
        let (round, fresh) = if triggers.is_empty() {
            if let Some(at) = trigger.and_then(|t| self.joined.iter().position(|(j, _)| *j == t)) {
                // 接着回并进来的那几行：同一轮，不再交「开始了」。
                let round = self.joined[at].1;
                self.joined.remove(at);
                (round, false)
            } else if let Some(at) = self.pending.iter().position(|p| p.expect == Expect::Facts) {
                let pending = self.pending.remove(at);
                match pending {
                    Some(pending) => (pending.round, pending.fresh),
                    None => return Vec::new(),
                }
            } else {
                return Vec::new();
            }
        } else {
            let matched = self
                .pending
                .iter()
                .position(|pending| match &pending.expect {
                    Expect::Lines(seqs) => seqs.iter().any(|seq| triggers.contains(seq)),
                    Expect::Facts => false,
                });
            match matched.and_then(|at| self.pending.remove(at)) {
                Some(pending) => (pending.round, pending.fresh),
                None => return Vec::new(),
            }
        };
        self.running.push_back(Running {
            turn,
            round,
            seen: 0,
            blocks: HashMap::new(),
            joined: Vec::new(),
            says: VecDeque::new(),
        });
        while self.running.len() > RUNNING_MAX {
            self.running.pop_front();
        }
        if fresh {
            vec![Thought::Started { round }]
        } else {
            Vec::new()
        }
    }

    fn delta(&mut self, turn: u64, body: &Value) -> Vec<Thought> {
        let Some(running) = self.running_mut(turn) else {
            return Vec::new();
        };
        let round = running.round;
        let index = body["index"].as_u64().unwrap_or(0);
        if let Some(kind) = body["start"].as_str() {
            if running.blocks.len() < BLOCKS_MAX || running.blocks.contains_key(&index) {
                running.blocks.insert(index, kind.to_string());
            }
            return if kind == "tool_call" {
                vec![Thought::ToolStarted { round }]
            } else {
                Vec::new()
            };
        }
        match body["text"].as_str() {
            Some(text) if running.blocks.get(&index).map(String::as_str) == Some("text") => {
                vec![Thought::Text {
                    round,
                    text: text.to_string(),
                }]
            }
            _ => Vec::new(),
        }
    }

    fn ended(&mut self, turn: u64, body: &Value) -> Vec<Thought> {
        let Some(at) = self.running.iter().position(|running| running.turn == turn) else {
            return Vec::new();
        };
        let Some(running) = self.running.remove(at) else {
            return Vec::new();
        };
        // 并进来的那几行模型还没看到、这一轮又是正常结束的：核心马上另开一轮回它们，引擎的这一轮等那一轮结束。
        let continues = body["reason"].as_str() == Some("completed")
            && running.joined.iter().any(|seq| *seq > running.seen);
        if continues {
            return Vec::new();
        }
        self.joined.retain(|(_, round)| *round != running.round);
        vec![Thought::Ended {
            round: running.round,
        }]
    }

    /// 工具结果里有语音（`sent` 里 `voice: true` 的那一段）的，连同那次调用的字记下来。
    fn voice(&mut self, turn: u64, round: u64, body: &Value) {
        let Some(blob) = body["sent"]
            .as_array()
            .and_then(|sent| sent.iter().find(|item| item["voice"] == true))
            .and_then(|item| item["blob"].as_str())
        else {
            return;
        };
        let call = body["call_id"].as_str().unwrap_or_default();
        let text = self
            .running
            .iter()
            .find(|running| running.turn == turn)
            .and_then(|running| running.says.iter().find(|(id, _)| id == call))
            .map(|(_, text)| text.clone())
            .unwrap_or_default();
        self.voices.push_back(Sent {
            round,
            blob: blob.to_string(),
            text,
        });
        while self.voices.len() > VOICES_MAX {
            self.voices.pop_front();
        }
    }

    /// 核心的轮 `turn` 是不是跟着的（对上了登记、或者 [`Turns::adopt`] 收下的）。宿主的「在写的回答」用它认出主线上不是宿主
    /// 开的轮（施工 LV-37）。
    // 只有在写的回答（施工 LV-37）用，D 步接上以后去掉 `allow`。
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn running(&self, turn: u64) -> bool {
        self.running.iter().any(|running| running.turn == turn)
    }

    /// 收下一个不是宿主登记过的核心的轮（主线上别人开的，施工 LV-37）：之后它的事件照样换成头脑的事件，`round` 是调用者给的。
    /// 已经跟着的不变。
    // 只有在写的回答（施工 LV-37）用，D 步接上以后去掉 `allow`。
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn adopt(&mut self, turn: u64, round: u64) {
        if self.running(turn) {
            return;
        }
        self.running.push_back(Running {
            turn,
            round,
            seen: 0,
            blocks: HashMap::new(),
            joined: Vec::new(),
            says: VecDeque::new(),
        });
        while self.running.len() > RUNNING_MAX {
            self.running.pop_front();
        }
    }

    /// 取走朗读工具交出、还没取的语音（照先后）。
    pub fn take_voices(&mut self) -> Vec<Sent> {
        self.voices.drain(..).collect()
    }

    fn running_mut(&mut self, turn: u64) -> Option<&mut Running> {
        self.running.iter_mut().find(|running| running.turn == turn)
    }

    fn round_of(&self, turn: u64) -> Option<u64> {
        self.running
            .iter()
            .find(|running| running.turn == turn)
            .map(|running| running.round)
    }

    /// 留着的东西各有多少（登记的、跟着的、等接着的）：量上限用。
    #[cfg(test)]
    fn held(&self) -> (usize, usize, usize) {
        (self.pending.len(), self.running.len(), self.joined.len())
    }
}

/// 记下这次模型响应里朗读工具（`say`）的字：`tool_call` 块的 `args` 是 JSON 字符串，取它的 `text`。
fn remember_says(running: &mut Running, body: &Value) {
    for block in body["blocks"].as_array().into_iter().flatten() {
        if block["type"] != "tool_call" || block["name"] != "say" {
            continue;
        }
        let args: Value = block["args"]
            .as_str()
            .and_then(|args| serde_json::from_str(args).ok())
            .unwrap_or(Value::Null);
        let text = args["text"].as_str().unwrap_or_default().to_string();
        let call = block["call_id"].as_str().unwrap_or_default().to_string();
        running.says.push_back((call, text));
        while running.says.len() > SAYS_MAX {
            running.says.pop_front();
        }
    }
}

#[cfg(test)]
mod tests;
