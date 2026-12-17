//! 核心推来的事件（施工 LV-37）：主线的人话进缓存；支线封存了退订；别的交给那条线的认轮（[`crate::turns::Turns`]），换成
//! 头脑的事件，再照活分给它的段。主线上认不上的 `turn.started` 是外来的轮（主人在网页里打字、斜杠命令）：主线算忙，它写出来的
//! 话是一段「主人」的话。认不得的种类（清空、压缩……）`Turns` 交回空的，这里也不动。

use serde_json::Value;
use voice_engine::Thought;

use super::job::{Job, Write};
use super::{Do, Writing};

impl Writing {
    pub(super) fn event(&mut self, now: u64, session: &str, event: &Value, out: &mut Vec<Do>) {
        let main = self.main.as_deref() == Some(session);
        if main {
            self.heard.push(event);
        }
        let kind = event["kind"].as_str().unwrap_or_default();
        if kind == "session.sealed" && self.lanes.iter().any(|lane| lane.session == session) {
            self.lanes.retain(|lane| lane.session != session);
            self.turns.remove(session);
            out.push(Do::Unsubscribe {
                session: session.to_string(),
            });
            return;
        }
        let Some(turns) = self.turns.get_mut(session) else {
            return;
        };
        let thoughts = turns.event(session, event);
        let voices = turns.take_voices();
        let turn = event["turn"].as_u64();
        let mut foreign = None;
        if kind == "turn.started"
            && let Some(turn) = turn
            && !turns.running(turn)
            && main
        {
            self.next += 1;
            let id = self.next;
            turns.adopt(turn, id);
            foreign = Some(Job::foreign(id, now, turn));
        }
        if let Some(job) = foreign {
            self.jobs.push(job);
        }
        let limit = self.limits.steps_after_yield;
        let mut runaway = Vec::new();
        for thought in thoughts {
            let Some(job) = self.job_mut(thought.round()) else {
                continue;
            };
            job.last_event = now;
            match thought {
                Thought::Started { .. } => {
                    if kind == "turn.started" {
                        job.turn = turn;
                    }
                    job.started(out);
                }
                Thought::Text { text, .. } => job.text(text, out),
                Thought::ToolStarted { .. } => {
                    if let Some(why) = job.tool_started(now, limit, out) {
                        runaway.push((job.id, why));
                    }
                }
                Thought::ToolReturned { .. } => job.tool_returned(),
                Thought::Ended { .. } => job.ended(out),
                Thought::Direct { .. } => {}
            }
        }
        for (id, why) in runaway {
            self.cancel(id, why, out);
        }
        for sent in voices {
            if self
                .jobs
                .iter()
                .any(|job| job.id == sent.round && job.write != Write::Waiting)
            {
                out.push(Do::Fetch {
                    job: sent.round,
                    session: session.to_string(),
                    blob: sent.blob,
                    text: sent.text,
                });
            }
        }
    }
}
