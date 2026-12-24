//! 会话推来的事件变成引擎要的头脑事件（施工 LV-5 第二节乙）：出了一段字（只要正文块的）、这一轮结束了。
//!
//! 核心的一轮（`turn`，值是那一轮 `turn.started` 的序号）是引擎的哪一轮（`round`），由调用者认了再告诉这里（[`Turns::adopt`]，见
//! [`crate::host::round`]）；接着回并进来的话的那一轮这里自己认。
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

    /// 核心推来的一条事件（`event` 推送的 `session`、`event`）：写出了一段字、这一轮结束了的交回来。别的会话的、没有跟着的轮
    /// 的，交回空的。
    pub fn event(&mut self, session: &str, event: &Value) -> Option<Thought> {
        if self.session.as_deref() != Some(session) {
            return None;
        }
        let body = &event["body"];
        let turn = event["turn"].as_u64()?;
        match event["kind"].as_str()? {
            "turn.started" => self.continued(turn, body),
            "model.delta" => return self.delta(turn, body),
            "message.assistant" => {
                let running = self.running_mut(turn)?;
                running.seen = running.seen.max(body["seen"].as_u64().unwrap_or(0));
                running.blocks.clear();
                remember_says(running, body);
            }
            "tool.result" => {
                let round = self.round_for(turn)?;
                self.voice(turn, round, body);
            }
            "turn.joined" => {
                let seq = event["seq"].as_u64()?;
                let running = self.running_mut(turn)?;
                running.joined.push(seq);
                let round = running.round;
                self.joined.push_back((seq, round));
                while self.joined.len() > JOINED_MAX {
                    self.joined.pop_front();
                }
            }
            "turn.ended" => return self.ended(turn, body),
            _ => {}
        }
        None
    }

    /// 核心接着回并进来的那几行，另开了一轮：同一轮。
    fn continued(&mut self, turn: u64, body: &Value) {
        let trigger = body["trigger"].as_u64();
        let mut joined = self.joined.iter();
        if let Some(at) = joined.position(|(seq, _)| Some(*seq) == trigger)
            && let Some((_, round)) = self.joined.remove(at)
        {
            self.adopt(turn, round);
        }
    }

    fn delta(&mut self, turn: u64, body: &Value) -> Option<Thought> {
        let running = self.running_mut(turn)?;
        let index = body["index"].as_u64().unwrap_or(0);
        if let Some(kind) = body["start"].as_str() {
            if running.blocks.len() < BLOCKS_MAX || running.blocks.contains_key(&index) {
                running.blocks.insert(index, kind.to_string());
            }
            return None;
        }
        let text = body["text"].as_str()?.to_string();
        let round = running.round;
        let written = running
            .blocks
            .get(&index)
            .is_some_and(|kind| kind == "text");
        written.then_some(Thought::Text { round, text })
    }

    fn ended(&mut self, turn: u64, body: &Value) -> Option<Thought> {
        let at = self.running.iter().position(|one| one.turn == turn)?;
        let running = self.running.remove(at)?;
        // 并进来的那几行模型还没看到、这一轮又是正常结束的：核心马上另开一轮回它们，引擎的这一轮等那一轮结束。
        let continues = body["reason"].as_str() == Some("completed")
            && running.joined.iter().any(|seq| *seq > running.seen);
        if continues {
            return None;
        }
        let round = running.round;
        self.joined.retain(|(_, of)| *of != round);
        Some(Thought::Ended { round })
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

    /// 核心的轮 `turn` 跟着的是哪一轮（调用者给的编号）；没有跟着的是空的。
    pub fn round_for(&self, turn: u64) -> Option<u64> {
        let running = self.running.iter().find(|running| running.turn == turn);
        running.map(|running| running.round)
    }

    /// 跟着核心的一轮，之后它的事件换成 `round` 的事。已经跟着的不变。
    pub fn adopt(&mut self, turn: u64, round: u64) {
        if self.round_for(turn).is_some() {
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

    /// 留着的东西各有多少（跟着的、等接着的）：量上限用。
    #[cfg(test)]
    fn held(&self) -> (usize, usize) {
        (self.running.len(), self.joined.len())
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
