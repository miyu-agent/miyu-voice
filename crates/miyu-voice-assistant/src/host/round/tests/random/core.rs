//! 假的核心：一个会话一次只跑一轮。有一轮在跑的时候来开轮的并进去；那一轮没再请求就结束的，接着开一轮回它们。

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::super::{ended_by, into, returned, started, started_by, writes, wrote};
use crate::host::round::Respond;

/// 谁开的一轮。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum By {
    #[default]
    Host,
    /// 外面的：开它的那一条。
    Outside(u64),
    /// 人要的压缩。
    Compaction,
}

/// 在跑的一轮。
#[derive(Debug, Clone, Default)]
pub(super) struct Turn {
    pub(super) id: u64,
    pub(super) by: By,
    /// 哪几轮的话开的它、并进了它。
    pub(super) rounds: BTreeSet<u64>,
    /// 是接着哪几轮回并进来的话的。
    pub(super) after: BTreeSet<u64>,
    /// 写过几段字。
    pub(super) texts: u64,
    /// 在路上的这一次请求看到了哪里。
    seen: u64,
    /// 并进来、还没看到的。
    joined: Vec<u64>,
    tools: Vec<&'static str>,
    /// 再也没有动静了。
    pub(super) mute: bool,
}

#[derive(Debug)]
pub(super) struct Core {
    pub(super) name: String,
    /// 记到了第几号。
    pub(super) seq: u64,
    pub(super) running: Option<Turn>,
    /// 当过触发的。
    pub(super) answered: BTreeSet<u64>,
    /// 来了、还没听到的回报、打的字。
    unheard: Vec<u64>,
    /// 结束了的。
    pub(super) over: Vec<Turn>,
    /// 推给宿主的。
    pub(super) pushes: Vec<Value>,
}

impl Core {
    pub(super) fn new(name: String) -> Core {
        Core {
            name,
            seq: 100,
            running: None,
            answered: BTreeSet::new(),
            unheard: Vec::new(),
            over: Vec::new(),
            pushes: Vec::new(),
        }
    }

    pub(super) fn next(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// 收下一次 `session.respond`：回应里的 `events`。
    pub(super) fn respond(&mut self, respond: &Respond) -> Vec<u64> {
        let mut events = Vec::new();
        for seq in &respond.to {
            assert!(self.answered.insert(*seq), "{seq} 当过触发了");
        }
        if respond.fact.is_some() {
            events.push(self.next());
        }
        let seq = self.next();
        events.push(seq);
        if let Some(turn) = &mut self.running {
            turn.rounds.insert(respond.round);
            turn.joined.push(seq);
            // 只有事实的，`triggers` 是空的。
            self.pushes.push(into(turn.id, seq, &respond.to));
        } else {
            let event = match respond.to[..] {
                [] => started_by(seq, events[0]),
                _ => started(seq, &respond.to),
            };
            self.start(event, By::Host);
            self.running.as_mut().unwrap().rounds.insert(respond.round);
            // 开头跟着记的几块事实也在回应里。
            let fact = self.next();
            events.push(fact);
            self.pushes
                .push(json!({"kind": "context.injected", "seq": fact, "turn": seq, "body": {}}));
        }
        events
    }

    fn start(&mut self, event: Value, by: By) {
        let id = event["turn"].as_u64().unwrap();
        self.pushes.push(event);
        self.unheard.clear();
        self.running = Some(Turn {
            id,
            by,
            seen: id,
            ..Turn::default()
        });
    }

    /// 来了一份回报、一句打的字：闲着就照它开一轮。
    pub(super) fn arrives(&mut self, typed: bool) {
        let seq = self.next();
        let (kind, by) = if typed {
            ("message.user", "person")
        } else {
            ("child.reported", "session")
        };
        self.pushes
            .push(json!({"kind": kind, "seq": seq, "by": {"kind": by}, "body": {}}));
        self.unheard.push(seq);
        if self.running.is_none() {
            self.follow(&Turn::default());
        }
    }

    /// 人要的压缩单开的一轮。
    pub(super) fn compacts(&mut self) {
        if self.running.is_none() {
            let id = self.next();
            let event = json!({"kind": "turn.started", "seq": id, "turn": id, "body": {}});
            self.start(event, By::Compaction);
        }
    }

    /// 照没听到的最后那一条接着开；`before` 有并进来、没听到的话的，这一轮也是回它们的。
    fn follow(&mut self, before: &Turn) {
        let last = self.unheard.iter().max().copied().unwrap();
        let id = self.next();
        let by = if before.joined.contains(&last) {
            By::Host
        } else {
            By::Outside(last)
        };
        self.start(started_by(id, last), by);
        if let (Some(turn), false) = (&mut self.running, before.joined.is_empty()) {
            turn.rounds.clone_from(&before.rounds);
            turn.after.clone_from(&before.after);
            turn.after.insert(before.id);
        }
    }

    pub(super) fn end(&mut self, reason: &str, by: &str) {
        let Some(turn) = self.running.take() else {
            return;
        };
        self.pushes.push(ended_by(turn.id, reason, by));
        self.unheard.extend(&turn.joined);
        if reason == "completed" && !self.unheard.is_empty() {
            self.follow(&turn);
        }
        self.over.push(turn);
    }

    /// 一个工具回来了；都回来了就再请求一次。
    pub(super) fn returns(&mut self) -> bool {
        let Some(turn) = &mut self.running else {
            return false;
        };
        let Some(tool) = turn.tools.pop() else {
            return false;
        };
        self.pushes.push(returned(turn.id, tool));
        if turn.tools.is_empty() {
            turn.seen = self.seq;
            turn.joined.clear();
            self.unheard.clear();
        }
        true
    }

    /// 打断的时候正在改文件：叫它停，停稳了才结束，这之前不再往下走。
    pub(super) fn settles(&mut self) -> bool {
        let Some(turn) = &mut self.running else {
            return false;
        };
        let edits = turn.tools.contains(&"shell");
        // 又打断一次的不再等了。
        edits && !std::mem::replace(&mut turn.mute, true)
    }

    /// 一个工具一直不回来。
    pub(super) fn hangs(&self) -> bool {
        let running = self.running.as_ref();
        running.is_some_and(|turn| turn.mute && !turn.tools.is_empty())
    }

    /// 写出一段字：`会话/核心的轮/第几段`。
    pub(super) fn writes(&mut self) {
        if let Some(turn) = &mut self.running {
            turn.texts += 1;
            let text = format!("{}/{}/{}", self.name, turn.id, turn.texts);
            self.pushes.extend(writes(turn.id, &text));
        }
    }

    /// 一次请求写完了，调了这几个工具；没有调的这一轮就结束。
    pub(super) fn finishes(&mut self, tools: Vec<&'static str>) {
        let Some(turn) = &mut self.running else {
            return;
        };
        self.pushes.push(wrote(turn.id, turn.seen, &tools));
        turn.tools = tools;
        if turn.tools.is_empty() {
            self.end("completed", "module");
        }
    }
}
