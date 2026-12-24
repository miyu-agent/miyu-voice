//! 核心推来的事件（施工 LV-37、LV-43）：只看主线（施工 LV-60 起只有这一条）。人话进缓存，别的交给认轮
//! （[`crate::host::turns::Turns`]），换成头脑的事件，再照活分给它的段。
//!
//! 认轮（施工 LV-43，探针第 4 条）：带 `to` 开的轮照 `triggers` 认（`Turns`）；`Turns` 认不上的 `turn.started`，它的 `seq` 或者
//! `trigger` 在某件活开轮回应的 `events` 里的是那件活的（只带事实的一轮、并进别人那一轮以后接着开的一轮）；还有开轮的请求没回的，
//! 先压着（连同这一轮之后推来的事件），回应到了再定；都不是的是外来的轮（主人在网页里打字、斜杠命令、子代理的回报）：主线算忙，
//! 它写出来的话是一段「主人」的话（回报开的照普通的文字，施工 LV-51）。
//!
//! 工具（施工 LV-43）：工具开始时还不知道调的是什么，等这一批的 `message.assistant`：调的全是朗读工具 `say` 的不让出场。
//! 认不得的种类（清空、压缩……）`Turns` 交回空的，这里也不动。

use serde_json::Value;
use voice_engine::Thought;

use super::job::{Job, Write};
use super::{Do, Writing};

/// 压着的一个 `turn.started`：哪一轮、它的 `trigger`、之后推来的这一轮的事件。
#[derive(Debug, Clone)]
pub(super) struct Park {
    turn: u64,
    trigger: Option<u64>,
    events: Vec<Value>,
}

impl Writing {
    pub(super) fn event(&mut self, now: u64, session: &str, event: &Value, out: &mut Vec<Do>) {
        if self.main.as_deref() != Some(session) {
            return;
        }
        let kind = event["kind"].as_str().unwrap_or_default();
        self.heard.push(event);
        self.main_event(session, kind, event, out);
        let turn = event["turn"].as_u64();
        if let Some(turn) = turn
            && kind != "turn.started"
            && let Some(park) = self.parked.iter_mut().find(|park| park.turn == turn)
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

    /// 交给认轮、照活分。
    fn feed(&mut self, now: u64, session: &str, event: &Value, out: &mut Vec<Do>) {
        let kind = event["kind"].as_str().unwrap_or_default();
        let turns = &mut self.turns;
        // 结束了的这时还认得是哪件活的。
        let of = event["turn"]
            .as_u64()
            .and_then(|turn| turns.round_for(turn));
        let thoughts = turns.event(session, event);
        let voices = turns.take_voices();
        let turn = event["turn"].as_u64();
        let unmatched = kind == "turn.started" && turn.is_some_and(|turn| !turns.running(turn));
        let assistant = (kind == "message.assistant")
            .then(|| turn.and_then(|turn| turns.round_for(turn)))
            .flatten();
        // 那一轮是哪件活的：请求开始、写完、有话并进来（施工 LV-83）。
        let id = of.or_else(|| turn.and_then(|turn| turns.round_for(turn)));
        if let Some(job) = id.and_then(|id| self.job_mut(id)) {
            let body = &event["body"];
            match kind {
                "turn.started" => job.request(&triggers(body)),
                "tool.result" => job.request(&[]),
                "turn.ended" => job.turn_over(now),
                "message.assistant" => {
                    job.answered(now, body["seen"].as_u64().unwrap_or(0), out);
                }
                "turn.joined" => {
                    let seq = event["seq"].as_u64().unwrap_or(0);
                    job.turn_joined(now, seq, &triggers(body));
                }
                _ => {}
            }
        }
        if unmatched && let Some(turn) = turn {
            self.started_unmatched(now, turn, event, out);
        }
        if let Some(id) = assistant {
            self.tools_named(now, id, event, out);
            if let Some(job) = self.job_mut(id) {
                job.written(out);
            }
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
                Thought::Ended { .. } => job.ended(now, out),
                Thought::Direct { .. }
                | Thought::Stopped { .. }
                | Thought::Next { .. }
                | Thought::Took { .. }
                | Thought::Revised { .. } => {}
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

    /// `Turns` 认不上的 `turn.started`：照开轮回应的 `events` 认；有请求没回的先压着；都不是的是外来的轮。
    fn started_unmatched(&mut self, now: u64, turn: u64, event: &Value, out: &mut Vec<Do>) {
        let trigger = event["body"]["trigger"].as_u64();
        if self.claim(now, turn, trigger, out) {
            return;
        }
        if self.waiting_answer() {
            self.parked.push(Park {
                turn,
                trigger,
                events: Vec::new(),
            });
            return;
        }
        self.foreign(now, turn, trigger);
    }

    /// 有开轮的请求还没回（回了才认得出压着的是不是它的）。
    fn waiting_answer(&self) -> bool {
        self.jobs.iter().any(|job| job.write == Write::Responding)
    }

    /// `turn` 的 `seq` 或者 `trigger` 在某件还没认上轮的活的开轮回应里：认给它（`Turns::adopt`），交回认上了没有。
    fn claim(&mut self, now: u64, turn: u64, trigger: Option<u64>, out: &mut Vec<Do>) -> bool {
        let Some(job) = self.jobs.iter_mut().find(|job| {
            job.turn.is_none()
                && job.on_main()
                && (job.answer.contains(&turn) || trigger.is_some_and(|t| job.answer.contains(&t)))
        }) else {
            return false;
        };
        let id = job.id;
        job.turn = Some(turn);
        job.last_event = now;
        job.request(&[]);
        job.started(out);
        self.turns.adopt(turn, id);
        true
    }

    /// 认不上的一轮：外来的轮。
    fn foreign(&mut self, now: u64, turn: u64, trigger: Option<u64>) {
        self.next += 1;
        let id = self.next;
        self.turns.adopt(turn, id);
        // 人发话开的才算「主人」（施工 LV-51）；子代理的回报、定时这类照普通的文字。
        let typed = trigger.is_some_and(|trigger| self.typed.contains(&trigger));
        self.add(Job::foreign(id, now, turn, typed));
    }

    /// 开轮的回应到了：压着的照回应认，认不上的、也没有别的请求在等的算外来的；认定了的把压着的事件照先后补交。
    pub(super) fn settle_parked(&mut self, now: u64, out: &mut Vec<Do>) {
        let Some(main) = self.main.clone() else {
            return;
        };
        for park in self.parked.clone() {
            let decided = self.claim(now, park.turn, park.trigger, out)
                || (!self.waiting_answer() && {
                    self.foreign(now, park.turn, park.trigger);
                    true
                });
            if !decided {
                continue;
            }
            self.parked.retain(|kept| kept.turn != park.turn);
            for event in park.events {
                self.feed(now, &main, &event, out);
            }
        }
    }
}

/// 开这一轮的、并进来的几条的序号。
fn triggers(body: &Value) -> Vec<u64> {
    body["triggers"]
        .as_array()
        .into_iter()
        .flatten()
        .chain([&body["trigger"]])
        .filter_map(Value::as_u64)
        .collect()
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
