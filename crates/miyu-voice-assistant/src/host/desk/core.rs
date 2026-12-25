//! 照 [`Rounds`](crate::host::round::Rounds) 交回的事调核心、报给引擎（施工 LV-91）。
//!
//! - 开轮（`session.respond`）：`to` 是要回的几条，画面在最前面；「当前情况」放在 `tail`，一条能回的都没有的用它当事实开轮。开轮以前先把
//!   攒着的「念到哪里、哪几句没念」记进会话（`session.note`）。并进的只带 `to`。主线的会话没了的重开，或者回到自己的会话。
//! - 打断（`session.interrupt`）：真的停了没有看推来的 `turn.ended`，没打成的只记一笔。
//! - 取回朗读工具的语音（施工 LV-12），当那一轮的一句交给引擎。
//! - 主线被清空、压缩了（施工 LV-51、LV-53）：照开会话时同一条路重新记语音的说明和人名（`intro`），推字幕事件 `cleared`（带
//!   `why`）。

use serde_json::{Value, json};
use voice_engine::Thought;

use super::{Booked, Desk, OUTSIDE, gone, lock};
use crate::host::parts;
use crate::host::round::{Do, Respond, Tell};
use crate::host::turns::Sent;
use crate::host::words::since::Kind;

impl Desk {
    pub(super) fn act(&mut self, todo: Do) {
        match todo {
            Do::Look { round, to } => self.look(round, &to),
            Do::Respond(respond) => self.respond(&respond),
            Do::Interrupt { round, session } => {
                self.journal
                    .note("interrupt", json!({"round": round, "session": session}));
                let params = json!({"session": session, "queued": "keep"});
                let _ = self.call("session.interrupt", params);
            }
            Do::Fetch { session, sent } => self.fetch(&session, sent),
            Do::Tell { round, tell } => self.tell(round, tell),
        }
    }

    /// 开轮或者并进，结果当场交回去。
    fn respond(&mut self, respond: &Respond) {
        let session = respond.session.as_str();
        let opens = respond.join.is_none();
        if opens && !self.facts.is_empty() {
            let facts = std::mem::take(&mut self.facts).into_iter();
            let facts: Vec<Value> = facts.map(|text| voice(&text)).collect();
            let _ = self.call("session.note", json!({"session": session, "facts": facts}));
        }
        let mut params = json!({"session": session});
        if !respond.to.is_empty() {
            params["to"] = json!(respond.to);
        }
        if respond.direct {
            params["direct"] = true.into();
        }
        if let Some(tail) = &respond.tail {
            params["tail"] = tail.as_str().into();
        }
        if let Some(fact) = &respond.fact {
            params["facts"] = json!([voice(fact)]);
        }
        self.journal.note(
            "respond",
            json!({"round": respond.round, "session": session, "to": respond.to, "direct": respond.direct, "join": !opens}),
        );
        let answer = self.call("session.respond", params);
        let lost = answer.as_ref().err().is_some_and(gone);
        let events = answer.ok().map(|answer| {
            let events = answer["events"].as_array().into_iter().flatten();
            events.filter_map(Value::as_u64).collect()
        });
        self.feed(|rounds| rounds.responded(respond, events));
        if lost && lock(&self.shared.session).as_deref() == Some(session) {
            if lock(&self.shared.scene).is_some() {
                self.lost_scene();
            } else {
                let _ = self.open();
            }
        }
    }

    fn fetch(&mut self, session: &str, sent: Sent) {
        let Sent { round, blob, text } = sent;
        match parts::fetch_voice(&self.core, session, &blob) {
            Ok(clip) => {
                self.journal.note(
                    "voice",
                    json!({"round": round, "ms": clip.duration, "chars": text.chars().count()}),
                );
                self.shared.engine(|engine| engine.voice(round, text, clip));
            }
            Err((reason, detail)) => self.journal.note(
                "voice",
                json!({"round": round, "code": reason, "why": detail}),
            ),
        }
    }

    /// 一轮的事报给引擎。
    pub(super) fn tell(&mut self, round: u64, tell: Tell) {
        let thought = match tell {
            Tell::Foreign { seq, owner } => {
                let id = OUTSIDE + seq;
                let kind = if owner { Kind::Typed } else { Kind::Report };
                self.lines
                    .insert(id, Booked::outside(seq, kind, (self.clock)()));
                Thought::Foreign { round, id, owner }
            }
            Tell::Text(text) => Thought::Text { round, text },
            Tell::Next => Thought::Next { round },
            Tell::Working => Thought::Working { round },
            Tell::Joined { id, joined } => Thought::Joined { round, id, joined },
            Tell::Silent => Thought::Silent { round },
            Tell::Ended => Thought::Ended { round },
            Tell::Failed => Thought::Failed { round },
            Tell::Stopped => Thought::Stopped { round },
        };
        self.shared.engine(|engine| engine.think(thought));
    }

    /// 核心推来一条事件。
    pub(super) fn pushed(&mut self, session: &str, event: &Value) {
        if event["kind"] == "context.compacted"
            && lock(&self.shared.session).as_deref() == Some(session)
        {
            let why = event["body"]["trigger"].as_str().unwrap_or_default();
            self.cleared(session, why);
        }
        self.feed(|rounds| rounds.pushed(session, event));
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
        self.shared
            .notify(json!({"kind": "cleared", "session": session, "why": why}));
    }
}

fn voice(text: &str) -> Value {
    json!({"kind": "voice", "text": text})
}
