//! 在写的回答（施工 LV-37 C 步，设计 LV-34 第九节）：宿主里一件件「要模型写一次回答」的活，和它们写出来、交给场控的一段段话。
//! 纯逻辑：不看钟、不连网、不调核心；进来的是事件和此刻（[`Writing::handle`]、[`Writing::text`]），出去的是要做的事
//! （[`Do`]），由调用者（D 步的 `desk`、`service`）照先后去做、把结果再交回来。
//!
//! - 一条文字交来先等着，场控请了才写（施工 LV-70，`waits.rs`）：场上空了才请，所以写一条、说一条；普通的一次可以请几条，写
//!   的时候主播说话了会收回。主人自己打的字不等，一到就写。
//! - 只有一条线（主线：语音会话、场景的会话，施工 LV-60）：请来的文字主线空着就在主线上开轮，忙着就等。场控开的轮（主人说
//!   的、不确定、安静太久、补谢）同样分派，排在文字的前面。主人说的轮来了而主线上那一件让出场了、手里没有待播的句子、不是主
//!   人直接说的：打断它（`dropped` 的 `why` 是 `preempted`），先开主人的轮；在写字的、主人直接说的照旧等。长的活由主会话自
//!   己派给后台的子代理，回报开的轮是外来的轮。
//! - 模型写出来的字存在这一段里，切出第一句（去掉括号旁白还有字、念得出来）就报好；场控开了轮再照先后交给引擎。
//! - 写的时候进了工具调用就让出场：开了轮的手里的播完就收尾，没开轮的撤掉；之后又写出来的话是后续（`<编号>+<n>`）。
//!   让出场以后只防乱转（批数、时长的上限），主人直接说的不管。
//! - 人对 AI 说的话打断前面的进行（施工 LV-83，`lines.rs` 的 `merge`）：那一轮还没出声的重来，由场控另开一轮；在调工具的并
//!   进去，工具不停，以前写好没出声的等着换（`job/joined.rs`）。
//! - 先后在场控（LV-36）：这里只管报好、撤掉、建后续。
//! - 主线上不是宿主开的轮（外来的轮）：主线算忙，写出来的话是一段「主人」的话。
//!
//! 认轮照旧用 [`crate::host::turns::Turns`]，跟着主线；`Turns` 交回的头脑事件里的「轮」是这里的活的编号。

mod events;
mod heard;
mod job;
mod lines;
mod look;
mod types;
mod waits;

#[cfg(test)]
mod tests;

use std::collections::VecDeque;

use voice_engine::Thought;
use voice_floor::Reason;

use crate::host::turns::Turns;

use job::{Job, Origin, Write};
pub use types::{Ask, Class, Do, Fact, In, Limits, Over, Refused, Text, Why};

/// 做完、拿掉了的活有过的轮最多记几个。
const PAST_MAX: usize = 16;

/// 在写的回答。
pub struct Writing {
    limits: Limits,
    main: Option<String>,
    /// 开轮以前要不要先要一张画面（施工 LV-79）：场景给得了才要。
    look: bool,
    /// 场景里：一条回答只念头一段（施工 LV-81）。
    brief: bool,
    /// 主线的认轮。
    turns: Turns,
    /// 交来了、场控还没请写的文字（施工 LV-70）。
    waits: waits::Waits,
    heard: heard::Cache,
    jobs: Vec<Job>,
    next: u64,
    facts: VecDeque<Fact>,
    hush_until: Option<u64>,
    /// 认不上、在等开轮的回应来定的 `turn.started`（施工 LV-43）。
    parked: Vec<events::Park>,
    /// 主线上做完、拿掉了的活有过的几轮（施工 LV-76）：「没说出来」比「打断」晚一步到，那时那件活多半已经拿掉了。
    past: VecDeque<u64>,
    /// 主线上最近的人发话（`message.user` 的序号，施工 LV-51）：外来的轮的 `trigger` 在这里面的才算「主人」。
    typed: VecDeque<u64>,
}

impl Default for Writing {
    fn default() -> Writing {
        Writing::new(Limits::default())
    }
}

impl Writing {
    /// 照 `limits` 建；还没有主线（交 [`In::Switch`]）。
    #[must_use]
    pub fn new(limits: Limits) -> Writing {
        Writing {
            heard: heard::Cache::new(limits.heard_max),
            limits,
            main: None,
            look: false,
            brief: false,
            turns: Turns::default(),
            waits: waits::Waits::default(),
            jobs: Vec::new(),
            next: 0,
            facts: VecDeque::new(),
            hush_until: None,
            parked: Vec::new(),
            past: VecDeque::new(),
            typed: VecDeque::new(),
        }
    }

    /// 交来一条文字：收下的先等着，场控请了（[`In::Invite`]）才写；主人自己打的收下就建一件活、接着分派（施工 LV-70）。普通的、
    /// 点名的，没播完的太多或者在「让它停」以后的那段时间里，回 [`Refused::Busy`]。
    ///
    /// # Errors
    ///
    /// 收不下：[`Refused::Busy`]。
    pub fn text(&mut self, now: u64, text: Text) -> Result<Vec<Do>, Refused> {
        if !matches!(text.class, Class::Paid | Class::Owner)
            && (self.hush_until.is_some_and(|until| now < until)
                || self.unfinished() >= self.limits.busy)
        {
            return Err(Refused::Busy);
        }
        if text.class == Class::Owner {
            let id = self.take_id();
            self.add(Job::new(id, now, Origin::Text(vec![text])));
        } else {
            self.waits.push(now, text);
        }
        let mut out = Vec::new();
        self.settle(now, &mut out);
        Ok(out)
    }

    /// 交一件事，交回要做的事（照先后做）。
    pub fn handle(&mut self, now: u64, input: In) -> Vec<Do> {
        let mut out = Vec::new();
        match input {
            In::Switch { main } => self.switch(main, &mut out),
            In::Start {
                round,
                reason,
                lines,
                seqs,
                direct,
            } => {
                // 宿主建的单位（文字的、外来的轮写出来的「主人」那一类，施工 LV-42 补上主人的：原来当成场控开的轮另去请求模型，
                // 没有可回的行、开不了，那一段一句都没播）绑上那一段。
                if matches!(
                    reason,
                    Reason::Paid | Reason::Named | Reason::Plain | Reason::Owner
                ) {
                    self.bind(round, lines.first().map(String::as_str), &mut out);
                } else if reason != Reason::Addressed
                    || !self.join_work(now, round, &seqs, direct, &mut out)
                {
                    let id = self.take_id();
                    let origin = Origin::Floor {
                        reason,
                        seqs,
                        direct,
                        round,
                    };
                    self.add(Job::new(id, now, origin));
                }
            }
            In::Merge {
                round,
                seqs,
                direct,
                quiet,
            } => self.merge(now, round, seqs, direct, quiet, &mut out),
            In::Invite { ids } => self.invite(now, &ids, &mut out),
            In::Recall { id } => self.recall(now, &id, &mut out),
            In::Late { ids } => self.waits.late(&ids, &mut out),
            In::Event { session, event } => self.event(now, &session, &event, &mut out),
            In::Looked { job, look } => self.looked(job, look),
            In::Responded { job, ok, events } => self.responded(now, job, ok, events, &mut out),
            In::Voice { job, text, clip } => {
                if let Some(job) = self.job_mut(job) {
                    job.last_event = now;
                    job.voice(text, clip, &mut out);
                }
            }
            In::Over { round, how } => self.over(round, how, &mut out),
            In::Unsaid { round, texts } => {
                if self.on_main(round) {
                    self.facts.push_back(Fact::Unsaid(texts));
                }
            }
            In::Hush => {
                self.hush_until = Some(now.saturating_add(self.limits.hush_ms));
                self.stop_all(Why::Stopped, &mut out);
            }
            In::Tick => self.tick(now, &mut out),
        }
        self.settle(now, &mut out);
        out
    }

    /// 正在写的线有几条（`conversation.status` 的 `writing`，施工 LV-43）：只有主线，忙是 1、空是 0（施工 LV-60）。
    #[must_use]
    pub fn writing(&self) -> usize {
        usize::from(self.main_busy())
    }

    /// 没播完的文字单位有几件：还没让出场的，或者手里有报好了、开了轮的段的（让出场、手里没有待播句子的不算）；付费的、点名
    /// 的还没请写的也算，普通的还没请写的不算（施工 LV-70）。
    #[must_use]
    pub fn unfinished(&self) -> usize {
        let units = self
            .jobs
            .iter()
            .filter(|job| {
                // 不是人发话开的外来的轮照普通的文字单位算一个（施工 LV-51）；收回了的不算（施工 LV-70）。
                let text = !job.texts().is_empty();
                (text || job.origin == Origin::Foreign { typed: false }) && job.counts()
            })
            .count();
        units + self.waits.named_or_paid()
    }

    /// 在不在场景里：一条回答只念头一段（施工 LV-81），之后建的活照它。
    pub fn set_brief(&mut self, on: bool) {
        self.brief = on;
    }

    fn add(&mut self, job: Job) {
        self.jobs.push(job.in_scene(self.brief));
    }

    fn take_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn job_mut(&mut self, id: u64) -> Option<&mut Job> {
        self.jobs.iter_mut().find(|job| job.id == id)
    }

    /// 场控为一个文字单位（头一段、后续）开了轮：绑上那一段；认不得的马上交 `Ended`（这一轮没东西说）。场控开的别的轮在
    /// [`Writing::handle`] 里建一件场控的活去分派。
    fn bind(&mut self, round: u64, id: Option<&str>, out: &mut Vec<Do>) {
        let id = id.unwrap_or_default();
        let bound = self
            .jobs
            .iter_mut()
            .any(|job| !job.cut && job.bind(id, round, out));
        if !bound {
            out.push(Do::Think(Thought::Ended { round }));
        }
    }

    /// 引擎报场控开的一轮到头了：被打断的、被收住的还在跑（没让出场）就打断它；主线上被打断的记「听到了哪里」（主线空了再记）。
    fn over(&mut self, round: u64, how: Over, out: &mut Vec<Do>) {
        let main = self.main.clone();
        let Some(job) = self.jobs.iter_mut().find(|job| job.bound(round)) else {
            return;
        };
        job.done(round);
        let running = matches!(job.write, Write::Running | Write::Responding);
        let cut = how != Over::Ended && job.yielded.is_none() && running;
        if cut {
            job.cut = true;
            if let Some(session) = job.session(main.as_deref()) {
                out.push(Do::Interrupt { session });
            }
        }
        if let Over::Interrupted { heard } = how
            && job.on_main()
        {
            self.facts.push_back(Fact::Interrupted(heard));
        }
    }

    fn on_main(&self, round: u64) -> bool {
        self.past.contains(&round)
            || self
                .jobs
                .iter()
                .any(|job| job.on_main() && job.has_round(round))
    }

    /// 钟：还没让出场的多久没动静、让出场以后跑了多久（不是主人直接说的）。
    fn tick(&mut self, now: u64, out: &mut Vec<Do>) {
        let limits = self.limits.clone();
        let late: Vec<u64> = self
            .jobs
            .iter()
            .filter(|job| job.live() && !job.direct())
            .filter(|job| match job.yielded {
                None => now.saturating_sub(job.last_event) >= limits.idle_ms,
                Some(at) => now.saturating_sub(at) >= limits.time_after_yield_ms,
            })
            .map(|job| job.id)
            .collect();
        for id in late {
            self.cancel(id, Why::Timeout, out);
        }
        self.waits.lost(now, self.limits.lost_ms, out);
        self.look_lost(now);
        for job in &mut self.jobs {
            if job.join_lost(now) {
                // 之后又开了的算外来的一轮，照样念。
                self.turns.forget(job.id);
                job.finish(out);
            }
        }
    }

    /// 收住一件活：还在跑的打断，没开轮的段撤掉，开了轮的段收尾；文字的推 `dropped`。
    fn cancel(&mut self, id: u64, why: Why, out: &mut Vec<Do>) {
        let main = self.main.clone();
        let Some(job) = self.job_mut(id) else {
            return;
        };
        if matches!(job.write, Write::Running | Write::Responding)
            && let Some(session) = job.session(main.as_deref())
        {
            out.push(Do::Interrupt { session });
        }
        job.fail(why, out);
    }

    /// 「让它停」、换场景：在写的全部取消（后台跑的也是），主线上写好了没开轮的记「没说出来」，全部拿掉。
    fn stop_all(&mut self, why: Why, out: &mut Vec<Do>) {
        let main = self.main.clone();
        for job in std::mem::take(&mut self.jobs) {
            if matches!(job.write, Write::Running | Write::Responding)
                && let Some(session) = job.session(main.as_deref())
            {
                out.push(Do::Interrupt { session });
            }
            if job.on_main() {
                let unsaid = job.unsaid();
                if !unsaid.is_empty() {
                    self.facts.push_back(Fact::Unsaid(unsaid));
                }
            }
            // 推 `dropped` 的：还没开过轮的、在后台跑的（让出场以后）；正在播的那一段被打断，字幕上有它那一轮的 `interrupted`。
            if !job.had_round() || job.yielded.is_some() {
                job.drop_texts(why, out);
            }
            // 主人自己打的（施工 LV-70）一交来场控就有它的单位，可能这时才在路上：撤掉，不然场控一直等它写好、什么都不请。
            if job.typed_text() && !job.had_round() {
                out.push(Do::Withdraw { id: job.unit() });
            }
        }
        // 还没请写的也不会再回了（施工 LV-70）。
        self.waits.clear(why, out);
        self.parked.clear();
        // 认轮也重来：打断的那几轮推来的结束不再对上任何一件活。
        if let Some(main) = &self.main {
            self.turns.follow(main);
        }
    }

    /// 主线换了：以前的全部收掉（不设「让它停」以后的那段时间），主线缓存、认轮清空。
    fn switch(&mut self, main: Option<String>, out: &mut Vec<Do>) {
        self.stop_all(Why::Switched, out);
        self.waits.forget_used();
        self.facts.clear();
        self.past.clear();
        self.heard = heard::Cache::new(self.limits.heard_max);
        self.turns = Turns::default();
        if let Some(main) = &main {
            self.turns.follow(main);
        }
        self.main = main;
    }

    /// 每件事做完：拿掉做完了的活，主线空着时记攒着的事实，再分派。
    fn settle(&mut self, now: u64, out: &mut Vec<Do>) {
        let mut kept = Vec::new();
        for mut job in std::mem::take(&mut self.jobs) {
            if !job.lost.is_empty() {
                self.facts
                    .push_back(Fact::Unsaid(std::mem::take(&mut job.lost)));
            }
            if job.finished() {
                if job.write == Write::Ended && !job.reported {
                    job.drop_texts(Why::Silent, out);
                }
                if job.on_main() {
                    self.past.extend(job.rounds());
                }
            } else {
                kept.push(job);
            }
        }
        self.jobs = kept;
        while self.past.len() > PAST_MAX {
            self.past.pop_front();
        }
        if self.main.is_some() && !self.main_busy() {
            out.extend(self.facts.drain(..).map(Do::Note));
        }
        self.dispatch(now, out);
    }
}
