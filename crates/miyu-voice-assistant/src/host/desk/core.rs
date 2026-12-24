//! 照在写的回答交回的事调核心（施工 LV-43），做完把结果再交回去。
//!
//! - 开轮（`session.respond`）：文字的带「只回这几条」（kind `another-line`，有平台编号才带），普通的交来以后有人说过话的另
//!   带 `tail`；主人说的带 `tail` 那一句、`direct` 照旧；补谢、安静太久、不确定，还有几条都是收回来重新写的文字（施工
//!   LV-70），只带事实（当前情况那一句，kind `voice`）；并进的只带 `to`。结果交回
//!   `In::Responded`（带回应的 `events`：认只带事实的那一轮用）。主线的会话没了的照旧重开或者回到自己的会话。
//! - 开轮以前要画面（`look.rs`，施工 LV-79）：要回来的放进 `to` 的最前面。
//! - 打断（`session.interrupt`）：只调、不交回。
//! - 主线的事实（打断、没说出来）照 `words.rs` 原样拼，记在主线（`session.note`）。
//! - 取回朗读工具的语音（推送的线程上一般就做了，这里是补交压着的推送时生出来的）。
//! - 主线被清空、压缩了（施工 LV-51、LV-53）：照开会话时同一条路重新记语音的说明和人名（`intro`），推字幕事件 `cleared`（带
//!   `why`）。

use serde_json::{Value, json};

use super::{Desk, gone, lock};
use crate::host::words;
use crate::host::writing::{Ask, Class, Do, Fact, In};

impl Desk {
    /// 做一件调核心的事。
    pub(super) fn core_do(&mut self, todo: Do) {
        match todo {
            todo @ Do::Respond { .. } => self.respond(todo),
            Do::Look { job, session, to } => self.look(job, &session, &to),
            Do::Interrupt { session } => {
                self.journal.note("interrupt", json!({"session": session}));
                let _ = self.call(
                    "session.interrupt",
                    json!({"session": session, "queued": "keep"}),
                );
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
            look,
            msgs,
            first,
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
        // 画面放在最前面（施工 LV-79）；它不算回的谁：只带事实开的轮，事实照带。
        let lines: Vec<u64> = look.into_iter().chain(to.iter().copied()).collect();
        if !lines.is_empty() {
            params["to"] = json!(lines);
        }
        if direct {
            params["direct"] = true.into();
        }
        if !join {
            let mut facts = Vec::new();
            if let Some(text) = words::another_line(&msgs) {
                facts.push(json!({"kind": words::ANOTHER_LINE_KIND, "text": text}));
            }
            match self.tail(ask, round, first) {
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
            if answer.is_err() {
                // 不收的告诉在写的回答，它不用再等（施工 LV-83）。
                self.feed(In::Responded {
                    job,
                    ok: false,
                    events: Vec::new(),
                });
            }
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

    /// 这一轮的「当前情况」：文字的平常没有（施工 LV-82），普通的、回的最早那一条 `first` 交来以后有人说过话的有一句（施工
    /// LV-70）；场控开的照它开轮时记下的当前情况（`words::tail` 原样；主人私聊里对它说的不写；场景里只是接着 AI 说的另有
    /// 一句，施工 LV-84）。
    fn tail(&self, ask: Ask, round: Option<u64>, first: Option<u64>) -> Option<String> {
        match ask {
            Ask::Text(class) => {
                let spoken =
                    class == Class::Plain && first.is_some_and(|seq| self.spoken_since(seq));
                spoken.then(words::spoken_since)
            }
            Ask::Floor(_) => {
                let begun = round.and_then(|round| self.begun(round))?;
                // 主人私聊（施工 LV-55，语音助手）：对它说的不写是谁说的（私聊只有主人，说话人的写法在这里没有意思，原来的
                // 语音助手也不写）。
                let private =
                    self.shared.home.private && self.place.venue == self.shared.home.venue;
                let addressed = begun.start.reason == voice_floor::Reason::Addressed;
                if private && addressed {
                    return None;
                }
                // 场景里，AI 刚说完接着说的一句可能是对观众说的（施工 LV-84）。
                if addressed
                    && lock(&self.shared.scene).is_some()
                    && self.only_replies(&begun.start.lines)
                {
                    return Some(words::right_after(begun.speaker.as_deref()));
                }
                words::tail(&begun.start, begun.speaker.as_deref(), &begun.words)
            }
        }
    }

    /// 序号 `seq` 以后有没有人说过话（主线上有不是文字的行，施工 LV-70）。
    fn spoken_since(&self, seq: u64) -> bool {
        self.lines
            .iter()
            .any(|booked| booked.seq > seq && !booked.id.starts_with('T'))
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
}
