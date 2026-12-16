//! 一轮一轮（施工 LV-5、LV-9）：开始一轮、并进、打断、收住（施工 LV-19）、记事实。每一轮记着是在哪个会话里开始的，打断、
//! 收住、没说出来的记到那个会话里。

use serde_json::json;
use voice_engine::{Heard, Thought};
use voice_floor::{Reason, Start};

use super::{Desk, ROUNDS_MAX, gone, lock};
use crate::words;

impl Desk {
    /// 开始一轮：有行可回的回这几行、带上当前情况；没有的只记当前情况那一句作为事实（它开始这一轮）。补上名字的一轮回的是
    /// 已经回过的那一条（再 `to` 核心会拒），也只记那一句作为事实。回的行都不在这个会话里了（换了场景）的，不开始。
    pub(super) fn start(&mut self, start: &Start) {
        let round = start.round;
        let Some(session) = self.session() else {
            self.shared.think(Thought::Ended { round });
            return;
        };
        let (seqs, speaker, words) = self.seqs(&start.lines);
        let thanks = start.reason == Reason::Thanks;
        if seqs.is_empty() && !start.lines.is_empty() && !thanks {
            self.journal
                .note("start", json!({"round": round, "lines_gone": start.lines}));
            self.shared.think(Thought::Ended { round });
            return;
        }
        let tail = words::tail(start, speaker.as_deref(), &words);
        let params = if seqs.is_empty() || thanks {
            let Some(fact) = tail else {
                self.shared.think(Thought::Ended { round });
                return;
            };
            lock(&self.shared.turns).expect_facts(round);
            json!({"session": session, "facts": [{"kind": "voice", "text": fact}]})
        } else {
            lock(&self.shared.turns).expect(round, seqs.clone(), true);
            let mut params = json!({"session": session, "to": seqs});
            if let Some(tail) = tail {
                params["tail"] = tail.into();
            }
            if self.direct(&start.lines) {
                params["direct"] = true.into();
                // 告诉引擎这一轮是主人直接说的：光调工具也不收住它（施工 LV-19）。在调核心以前交，排在这一轮的事件前头。
                self.shared.think(Thought::Direct { round });
            }
            params
        };
        self.rounds.push_back((round, session));
        while self.rounds.len() > ROUNDS_MAX {
            self.rounds.pop_front();
        }
        self.journal.note(
            "respond",
            json!({"round": round, "to": params["to"], "direct": params["direct"] == true}),
        );
        if let Err(error) = self.call("session.respond", params) {
            lock(&self.shared.turns).forget(round);
            self.shared.think(Thought::Ended { round });
            if gone(&error) {
                if lock(&self.shared.scene).is_some() {
                    self.lost_scene();
                } else {
                    let _ = self.open();
                }
            }
        }
    }

    /// 能不能向核心担保这几行是直接叫 AI 的（`session.respond` 的 `direct`，施工 LV-12）：每一行都还对得上，并且都是声音
    /// 认出来的主人、把握「确定」、判断是「对 AI 说」；有文字参与者的行、对不上的行就不担保。
    fn direct(&self, ids: &[String]) -> bool {
        !ids.is_empty()
            && ids.iter().all(|id| {
                self.lines
                    .iter()
                    .any(|booked| booked.id == *id && booked.direct)
            })
    }

    /// 这一轮是在哪个会话里开始的；没记着的算现在的会话。
    pub(super) fn session_of(&mut self, round: u64) -> Option<String> {
        let known = self
            .rounds
            .iter()
            .rev()
            .find(|(of, _)| *of == round)
            .map(|(_, session)| session.clone());
        known.or_else(|| self.session())
    }

    /// 并进正在跑的一轮（不带 `tail`：核心留着这一轮原来那一句）。这一轮不在现在的会话里的不并。
    pub(super) fn merge(&mut self, round: u64, ids: &[String]) {
        let (seqs, _, _) = self.seqs(ids);
        let Some(session) = self.session() else {
            return;
        };
        if seqs.is_empty() || self.session_of(round).as_deref() != Some(session.as_str()) {
            return;
        }
        lock(&self.shared.turns).expect(round, seqs.clone(), false);
        let mut params = json!({"session": session, "to": seqs});
        if self.direct(ids) {
            params["direct"] = true.into();
            self.shared.think(Thought::Direct { round });
        }
        if self.call("session.respond", params).is_err() {
            lock(&self.shared.turns).forget(round);
        }
    }

    /// 打断（排着的留着；已经结束了的回 `not_running`，照样记听到了哪里），记在这一轮的会话里。
    pub(super) fn interrupt(&mut self, round: u64, heard: &Heard) {
        let Some(session) = self.session_of(round) else {
            return;
        };
        let _ = self.call(
            "session.interrupt",
            json!({"session": session, "queued": "keep"}),
        );
        self.note_in(Some(session), &words::interrupted(heard));
    }

    /// 收住一轮（施工 LV-19：光调工具、一直不说话）：和打断走同一个方法（排着的留着），但是没有人打断它，不记「听到了哪里」，
    /// 不往会话里加别的话。已经结束了的回 `not_running`，只记一笔。
    pub(super) fn cancel(&mut self, round: u64) {
        let Some(session) = self.session_of(round) else {
            return;
        };
        self.journal.note("cancel", json!({"round": round}));
        let _ = self.call(
            "session.interrupt",
            json!({"session": session, "queued": "keep"}),
        );
    }

    /// 在 `session` 里记一块事实。
    pub(super) fn note_in(&self, session: Option<String>, text: &str) {
        if let Some(session) = session {
            let _ = self.call(
                "session.note",
                json!({"session": session, "facts": [{"kind": "voice", "text": text}]}),
            );
        }
    }
}
