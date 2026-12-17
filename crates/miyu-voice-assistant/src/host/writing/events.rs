//! 核心推来的事件（施工 LV-37、LV-43）：主线的人话进缓存；支线封存了退订；别的交给那条线的认轮（[`crate::host::turns::Turns`]），
//! 换成头脑的事件，再照活分给它的段。
//!
//! 认轮（施工 LV-43，探针第 4 条）：带 `to` 开的轮照 `triggers` 认（`Turns`）；`Turns` 认不上的 `turn.started`，它的 `seq` 或者
//! `trigger` 在这条线上某件活开轮回应的 `events` 里的是那件活的（只带事实的一轮、并进别人那一轮以后接着开的一轮）；这条线上还有
//! 开轮的请求没回的，先压着（连同这一轮之后推来的事件），回应到了再定；都不是的，主线上是外来的轮（主人在网页里打字、斜杠命令）：
//! 主线算忙，它写出来的话是一段「主人」的话。
//!
//! 工具（施工 LV-43）：工具开始时还不知道调的是什么，等这一批的 `message.assistant`：调的全是朗读工具 `say` 的不让出场。
//! 认不得的种类（清空、压缩……）`Turns` 交回空的，这里也不动。

use serde_json::Value;
use voice_engine::Thought;

use super::job::{Job, Place, Write};
use super::{Do, Writing};

/// 压着的一个 `turn.started`：哪条线、哪一轮、它的 `trigger`、之后推来的这一轮的事件。
#[derive(Debug, Clone)]
pub(super) struct Park {
    session: String,
    turn: u64,
    trigger: Option<u64>,
    events: Vec<Value>,
}

impl Writing {
    pub(super) fn event(&mut self, now: u64, session: &str, event: &Value, out: &mut Vec<Do>) {
        let kind = event["kind"].as_str().unwrap_or_default();
        if self.main.as_deref() == Some(session) {
            self.heard.push(event);
            self.main_event(session, kind, event, out);
        }
        if kind == "session.sealed" && self.lanes.iter().any(|lane| lane.session == session) {
            self.lanes.retain(|lane| lane.session != session);
            self.turns.remove(session);
            out.push(Do::Unsubscribe {
                session: session.to_string(),
            });
            return;
        }
        let turn = event["turn"].as_u64();
        if let Some(turn) = turn
            && kind != "turn.started"
            && let Some(park) = self
                .parked
                .iter_mut()
                .find(|park| park.session == session && park.turn == turn)
        {
            park.events.push(event.clone());
            return;
        }
        self.feed(now, session, event, out);
    }

    /// 主线上的两样（施工 LV-51）：人发话记下序号（外来的轮认「主人」用）；清空、压缩了交 `Cleared`（施工 LV-53 起压缩也算）。
    fn main_event(&mut self, session: &str, kind: &str, event: &Value, out: &mut Vec<Do>) {
        if kind == "message.user"
            && typed_by_person(event)
            && let Some(seq) = event["seq"].as_u64()
        {
            self.typed.push_back(seq);
            while self.typed.len() > TYPED_MAX {
                self.typed.pop_front();
            }
        }
        // 清空、压缩（人压的、自动压的）都补（施工 LV-53）：包记的说明压缩以后只进摘要，核心不原样再注入。
        if kind == "context.compacted" {
            out.push(Do::Cleared {
                session: session.to_string(),
                why: event["body"]["trigger"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            });
        }
    }

    /// 交给那条线的认轮、照活分。
    fn feed(&mut self, now: u64, session: &str, event: &Value, out: &mut Vec<Do>) {
        let kind = event["kind"].as_str().unwrap_or_default();
        let Some(turns) = self.turns.get_mut(session) else {
            return;
        };
        let thoughts = turns.event(session, event);
        let voices = turns.take_voices();
        let turn = event["turn"].as_u64();
        let unmatched = kind == "turn.started" && turn.is_some_and(|turn| !turns.running(turn));
        let assistant = (kind == "message.assistant")
            .then(|| turn.and_then(|turn| turns.round_for(turn)))
            .flatten();
        if unmatched && let Some(turn) = turn {
            self.started_unmatched(now, session, turn, event, out);
        }
        if let Some(id) = assistant {
            self.tools_named(now, id, event, out);
        }
        for thought in thoughts {
            let id = thought.round();
            let Some(job) = self.job_mut(id) else {
                continue;
            };
            job.last_event = now;
            match thought {
                Thought::Started { .. } => {
                    if kind == "turn.started" {
                        job.turn = turn;
                    }
                    job.started(out);
                    self.opened(id);
                }
                Thought::Text { text, .. } => job.text(text, out),
                Thought::ToolStarted { .. } => job.tool_started(),
                Thought::ToolReturned { .. } => job.tool_returned(),
                // 被人从外面打断的（施工 LV-51）：它那一段跟着停；宿主自己打断的照旧收尾。
                Thought::Ended { .. }
                    if kind == "turn.ended"
                        && event["body"]["reason"] == "interrupted"
                        && job.interrupted_outside() =>
                {
                    job.stopped_outside(out);
                }
                Thought::Ended { .. } => job.ended(out),
                Thought::Direct { .. } | Thought::Stopped { .. } => {}
            }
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

    /// 这一批工具调的是什么到了：全是 `say` 的不让出场；别的让出场，超了批数收住。
    fn tools_named(&mut self, now: u64, id: u64, event: &Value, out: &mut Vec<Do>) {
        let names: Vec<&str> = event["body"]["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "tool_call")
            .map(|block| block["name"].as_str().unwrap_or_default())
            .collect();
        let all_say = !names.is_empty() && names.iter().all(|name| *name == "say");
        let limit = self.limits.steps_after_yield;
        let why = self.job_mut(id).and_then(|job| {
            job.last_event = now;
            job.tools_named(all_say, now, limit, out)
        });
        if let Some(why) = why {
            self.cancel(id, why, out);
        }
    }

    /// 支线开过轮了：以后不用了不删，等它封存。
    fn opened(&mut self, id: u64) {
        let Some(Place::Lane(Some(lane))) = self
            .jobs
            .iter()
            .find(|job| job.id == id)
            .map(|job| job.place.clone())
        else {
            return;
        };
        for kept in &mut self.lanes {
            if kept.session == lane {
                kept.opened = true;
            }
        }
    }

    /// `Turns` 认不上的 `turn.started`：照开轮回应的 `events` 认；有请求没回的先压着；都不是的主线上是外来的轮。
    fn started_unmatched(
        &mut self,
        now: u64,
        session: &str,
        turn: u64,
        event: &Value,
        out: &mut Vec<Do>,
    ) {
        let trigger = event["body"]["trigger"].as_u64();
        if self.claim(now, session, turn, trigger, out) {
            return;
        }
        if self.waiting_answer(session) {
            self.parked.push(Park {
                session: session.to_string(),
                turn,
                trigger,
                events: Vec::new(),
            });
            return;
        }
        self.foreign(now, session, turn, trigger);
    }

    /// 这条线上有开轮的请求还没回（回了才认得出压着的是不是它的）。
    fn waiting_answer(&self, session: &str) -> bool {
        let main = self.main.as_deref();
        self.jobs.iter().any(|job| {
            job.write == Write::Responding && job.session(main).as_deref() == Some(session)
        })
    }

    /// `turn` 的 `seq` 或者 `trigger` 在这条线上某件还没认上轮的活的开轮回应里：认给它（`Turns::adopt`），交回认上了没有。
    fn claim(
        &mut self,
        now: u64,
        session: &str,
        turn: u64,
        trigger: Option<u64>,
        out: &mut Vec<Do>,
    ) -> bool {
        let main = self.main.clone();
        let Some(job) = self.jobs.iter_mut().find(|job| {
            job.turn.is_none()
                && job.session(main.as_deref()).as_deref() == Some(session)
                && (job.answer.contains(&turn) || trigger.is_some_and(|t| job.answer.contains(&t)))
        }) else {
            return false;
        };
        let id = job.id;
        job.turn = Some(turn);
        job.last_event = now;
        job.started(out);
        if let Some(turns) = self.turns.get_mut(session) {
            turns.adopt(turn, id);
        }
        self.opened(id);
        true
    }

    /// 主线上认不上的一轮：外来的轮（支线上的不会有，丢掉）。
    fn foreign(&mut self, now: u64, session: &str, turn: u64, trigger: Option<u64>) {
        if self.main.as_deref() != Some(session) {
            return;
        }
        self.next += 1;
        let id = self.next;
        if let Some(turns) = self.turns.get_mut(session) {
            turns.adopt(turn, id);
        }
        // 人发话开的才算「主人」（施工 LV-51）；子代理的回报、定时这类照普通的文字。
        let typed = trigger.is_some_and(|trigger| self.typed.contains(&trigger));
        self.jobs.push(Job::foreign(id, now, turn, typed));
    }

    /// 开轮的回应到了：这条线上压着的照回应认，认不上的、这条线上也没有别的请求在等的算外来的；认定了的把压着的事件照先后
    /// 补交。
    pub(super) fn settle_parked(&mut self, now: u64, session: &str, out: &mut Vec<Do>) {
        let parked: Vec<Park> = self
            .parked
            .iter()
            .filter(|park| park.session == session)
            .cloned()
            .collect();
        for park in parked {
            let decided = self.claim(now, session, park.turn, park.trigger, out)
                || (!self.waiting_answer(session) && {
                    self.foreign(now, session, park.turn, park.trigger);
                    true
                });
            if !decided {
                continue;
            }
            self.parked
                .retain(|kept| !(kept.session == park.session && kept.turn == park.turn));
            for event in park.events {
                self.feed(now, session, &event, out);
            }
        }
    }
}

/// 主线上记下的人发话最多几条。
const TYPED_MAX: usize = 64;

/// 这一句是人发话（施工 LV-51）：本人（`person`）或者带 `owner` 的外部身份，并且不是旁听（`venue.ambient` 不是真）。人的头
/// 代主人说的一句没有 `venue`；桥报的弹幕、试用包记的听到的话都是旁听。
fn typed_by_person(event: &Value) -> bool {
    let by = &event["by"];
    let person = by["kind"] == "person" || (by["kind"] == "external" && by["owner"] == true);
    person && event["body"]["venue"]["ambient"] != true
}
