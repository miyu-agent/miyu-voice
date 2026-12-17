//! 照在写的回答交回的事调核心（施工 LV-43），做完把结果再交回去。
//!
//! - 开轮（`session.respond`）：文字的带「只回这几条」（kind `another-line`，有平台编号才带）和 `tail` 文字来了那一句；主人说的
//!   带 `tail` 那一句、`direct` 照旧；补谢、安静太久、不确定只带事实（当前情况那一句，kind `voice`）；并进的只带 `to`。结果交回
//!   `In::Responded`（带回应的 `events`：认只带事实的那一轮用）。主线的会话没了的照旧重开或者回到自己的会话。
//! - 分叉（`session.fork {seal_after: 1}`）、订阅支线（`after` 分叉点）、抄（照先后 `session.send`，`as`、`venue` 照原样加
//!   `ambient`）：结果交回 `In::Forked`、`In::ForkFailed`、`In::Subscribed`、`In::Copied`。
//! - 打断、退订、删支线（`session.delete`，探针第 3 条）：只调、不交回。
//! - 主线的事实（打断、没说出来）照 `words.rs` 原样拼，记在主线（`session.note`）。
//! - 支线说出口的话一行一条 `events.append {kind: "venue.delivered", body: {line, turn, to, msg, text}}`（探针附二第 3 条：`msg`
//!   是字符串、`turn` 要写、`to` 可以空），记在主线。
//! - 取回朗读工具的语音（推送的线程上一般就做了，这里是补交压着的推送时生出来的）。
//! - 主线被清空、压缩了（施工 LV-51、LV-53）：照开会话时同一条路重新记语音的说明和人名（`intro`），推字幕事件 `cleared`（带
//!   `why`）。

use serde_json::{Value, json};

use super::{Desk, gone, lock};
use crate::host::words;
use crate::host::writing::{Ask, Do, Fact, In, Line};

impl Desk {
    /// 做一件调核心的事。
    pub(super) fn core_do(&mut self, todo: Do) {
        match todo {
            todo @ Do::Respond { .. } => self.respond(todo),
            Do::Fork { job } => self.fork(job),
            Do::Subscribe { job, lane, after } => {
                let ok = self
                    .call(
                        "subscribe",
                        json!({"session": lane, "stream": "events", "after": after}),
                    )
                    .is_ok();
                self.feed(In::Subscribed { job, ok });
            }
            Do::Copy { job, lane, lines } => {
                let pairs = self.copy(&lane, &lines);
                self.feed(In::Copied { job, pairs });
            }
            Do::Interrupt { session } => {
                self.journal.note("interrupt", json!({"session": session}));
                let _ = self.call(
                    "session.interrupt",
                    json!({"session": session, "queued": "keep"}),
                );
            }
            Do::Unsubscribe { session } => {
                let _ = self.call(
                    "unsubscribe",
                    json!({"session": session, "stream": "events"}),
                );
            }
            Do::Delete { session } => {
                self.journal.note("delete", json!({"session": session}));
                let _ = self.call("session.delete", json!({"session": session}));
            }
            Do::Note(fact) => {
                let text = match fact {
                    Fact::Interrupted(heard) => words::interrupted(&heard),
                    Fact::Unsaid(texts) => words::unsaid(&texts),
                };
                if let Some(main) = lock(&self.shared.session).clone() {
                    let _ = self.call(
                        "session.note",
                        json!({"session": main, "facts": [{"kind": "voice", "text": text}]}),
                    );
                }
            }
            Do::Deliver {
                line,
                turn,
                to,
                texts,
            } => self.deliver(&line, turn, &to, texts),
            Do::Fetch {
                job,
                session,
                blob,
                text,
            } => match crate::host::parts::fetch_voice(&self.core, &session, &blob) {
                Ok(clip) => self.feed(In::Voice { job, text, clip }),
                Err((reason, detail)) => {
                    self.journal
                        .note("voice", json!({"job": job, "code": reason, "why": detail}));
                }
            },
            Do::Cleared { session, why } => self.cleared(&session, &why),
            // 交引擎的、推字幕的在交回时就做了（`Shared::apply`）。
            Do::Think(_)
            | Do::Ready { .. }
            | Do::Withdraw { .. }
            | Do::Follow { .. }
            | Do::Voice { .. }
            | Do::Dropped { .. } => {}
        }
    }

    /// 开轮或者并进（[`Do::Respond`]）。
    fn respond(&mut self, todo: Do) {
        let Do::Respond {
            job,
            session,
            to,
            msgs,
            ask,
            round,
            direct,
            join,
        } = todo
        else {
            return;
        };
        let session = session.as_str();
        let mut params = json!({"session": session});
        if !to.is_empty() {
            params["to"] = json!(to);
        }
        if direct {
            params["direct"] = true.into();
        }
        if !join {
            let mut facts = Vec::new();
            if let Some(text) = words::another_line(&msgs) {
                facts.push(json!({"kind": words::ANOTHER_LINE_KIND, "text": text}));
            }
            match self.tail(ask, round) {
                Some(tail) if to.is_empty() => facts.push(json!({"kind": "voice", "text": tail})),
                Some(tail) => params["tail"] = tail.into(),
                None => {}
            }
            if to.is_empty() && facts.is_empty() {
                // 没有行、也没有当前情况那一句（补谢却没有词）：开不了。
                self.feed(In::Responded {
                    job,
                    ok: false,
                    events: Vec::new(),
                });
                return;
            }
            if !facts.is_empty() {
                params["facts"] = Value::Array(facts);
            }
        }
        self.journal.note(
            "respond",
            json!({"job": job, "session": session, "to": params["to"], "direct": direct, "join": join}),
        );
        let answer = self.call("session.respond", params);
        if join {
            return;
        }
        let events: Vec<u64> = answer
            .as_ref()
            .ok()
            .and_then(|answer| answer["events"].as_array().cloned())
            .unwrap_or_default()
            .iter()
            .filter_map(Value::as_u64)
            .collect();
        let main = lock(&self.shared.session).as_deref() == Some(session);
        let lost = answer.as_ref().err().is_some_and(gone) && main;
        self.feed(In::Responded {
            job,
            ok: answer.is_ok(),
            events,
        });
        if lost {
            if lock(&self.shared.scene).is_some() {
                self.lost_scene();
            } else {
                let _ = self.open();
            }
        }
    }

    /// 这一轮的「当前情况」：文字的是文字来了那一句；场控开的照它开轮时记下的当前情况（`words::tail` 原样；主人私聊里对它说的
    /// 不写）。
    fn tail(&self, ask: Ask, round: Option<u64>) -> Option<String> {
        match ask {
            Ask::Text(_) => Some(words::text_arrived().to_string()),
            Ask::Floor(_) => {
                let begun = round.and_then(|round| self.begun(round))?;
                // 主人私聊（施工 LV-55，语音助手）：对它说的不写是谁说的（私聊只有主人，说话人的写法在这里没有意思，原来的
                // 语音助手也不写）。
                let private =
                    self.shared.home.private && self.place.venue == self.shared.home.venue;
                if private && begun.start.reason == voice_floor::Reason::Addressed {
                    return None;
                }
                words::tail(&begun.start, begun.speaker.as_deref(), &begun.words)
            }
        }
    }

    /// 分叉一条支线。
    fn fork(&mut self, job: u64) {
        let Some(main) = lock(&self.shared.session).clone() else {
            self.feed(In::ForkFailed { job });
            return;
        };
        match self.call("session.fork", json!({"session": main, "seal_after": 1})) {
            Ok(answer) => match (answer["session"].as_str(), answer["upto"].as_u64()) {
                (Some(lane), Some(upto)) => self.feed(In::Forked {
                    job,
                    lane: lane.to_string(),
                    upto,
                }),
                _ => self.feed(In::ForkFailed { job }),
            },
            Err(_) => self.feed(In::ForkFailed { job }),
        }
    }

    /// 照先后抄进支线，交回抄成了的（主线序号，支线序号）。
    fn copy(&self, lane: &str, lines: &[Line]) -> Vec<(u64, u64)> {
        let mut pairs = Vec::new();
        for line in lines.iter().filter(|line| !line.external.is_empty()) {
            let mut venue = json!({"ambient": true});
            if let Some(msg) = &line.msg {
                venue["msg"] = msg.clone().into();
            }
            if let Some(name) = &line.name {
                venue["name"] = name.clone().into();
            }
            let params = json!({"session": lane, "text": line.text,
                                "as": {"external": line.external}, "venue": venue});
            if let Some(at) = self
                .call("session.send", params)
                .ok()
                .and_then(|answer| answer["events"][0].as_u64())
            {
                pairs.push((line.seq, at));
            }
        }
        pairs
    }

    /// 主线被清空、压缩了：重新记开会话时的那几块事实，告诉打开场景的那个包（`why` 是 `context.compacted` 的 `trigger`）。
    fn cleared(&mut self, session: &str, why: &str) {
        self.journal
            .note("cleared", json!({"session": session, "why": why}));
        // 带 `keep` 记过的核心自己补（施工 LV-55 接 KF-1，`standing.rs`）；不认 `keep` 的核心上照旧自己补。
        if !self.kept(session) {
            let facts = self.intro(session);
            let _ = self.note_standing(session, &facts);
        }
        if let Some(notice) = self.shared.notice.get() {
            notice(json!({"kind": "cleared", "session": session, "why": why}));
        }
    }

    /// 支线说出口的话记回主线：一行一条 `venue.delivered`。
    fn deliver(&mut self, line: &str, turn: u64, to: &[String], texts: Vec<String>) {
        let Some(main) = lock(&self.shared.session).clone() else {
            return;
        };
        for text in texts {
            self.sent += 1;
            let msg = format!("{}-v{}", self.stamp, self.sent);
            let body = json!({"line": line, "turn": turn, "to": to, "msg": msg, "text": text});
            let _ = self.call(
                "events.append",
                json!({"session": main, "kind": "venue.delivered", "body": body}),
            );
        }
    }
}
