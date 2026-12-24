//! 主线（施工 LV-37，LV-60 起只有这一条）：忙不忙、分派、开轮、并进、开轮的结果和重来。
//!
//! 所有的活都在主线上一个接一个地开轮：主线忙（有活在开轮、在跑，含外来的轮）就等，那一轮结束就算空（不等它写的话播完）。场
//! 控请来的文字另外要等场上没有别的在说、马上要说的（施工 LV-70：写和念一前一后）；主人自己打的字不等。场景给得了画面的，开
//! 轮以前先要一张（施工 LV-79，`look.rs`）。
//! 主人说的轮来了而主线上那一件让出场了、手里没有待播的句子、又不是主人直接说的，打断它（施工 LV-60 乙）；那一件是人说话开的，
//! 不打断，并进去（施工 LV-83）。
//!
//! 认轮看推来的 `turn.started` 的 `triggers`；只带事实的一轮没有 `triggers`，照开轮回应的 `events` 认（施工 LV-43，探针第 4 条，
//! `events.rs`）。

use voice_engine::Thought;
use voice_floor::{Reason, Took};

use super::job::{Before, Job, Origin, Place, Write};
use super::{Ask, Class, Do, Fact, Why, Writing};

/// 一件活要回的主线序号。
fn targets(job: &Job) -> Vec<u64> {
    match &job.origin {
        Origin::Text(texts) => texts.iter().map(|text| text.seq).collect(),
        Origin::Floor { seqs, .. } => seqs.clone(),
        Origin::Foreign { .. } => Vec::new(),
    }
}

fn ask(job: &Job) -> Ask {
    match &job.origin {
        Origin::Text(texts) => Ask::Text(texts.first().map_or(Class::Plain, |text| text.class)),
        Origin::Floor { reason, .. } => Ask::Floor(*reason),
        Origin::Foreign { .. } => Ask::Floor(Reason::Addressed),
    }
}

/// 场控因为主人的声音开的轮（「主人说的」，`Reason::Addressed`；后续照「主人」那一类报）。
fn owner_round(job: &Job) -> bool {
    matches!(
        job.origin,
        Origin::Floor {
            reason: Reason::Addressed,
            ..
        }
    )
}

impl Writing {
    /// 主线忙：有活在主线上开轮、在跑（含外来的轮）。
    pub(super) fn main_busy(&self) -> bool {
        self.jobs.iter().any(holds_main)
    }

    /// 分派：场控开的活先（照先后），再文字的活（照先后，排在前面的没开轮后面的也等）。主线空着就在主线上开轮；忙着的等，
    /// 只有下一个是主人说的轮、占着主线的都能打断（`preemptible`）时打断它们再开。场上有别的在说（`on_stage`）的时候请来的文字
    /// 也等（施工 LV-70）：多半是请的那一刻主线还被后台的活占着，主线空出来时场上又有人在说了。
    pub(super) fn dispatch(&mut self, now: u64, out: &mut Vec<Do>) {
        if self.main.is_none() {
            return;
        }
        let busy_stage = self.jobs.iter().any(Job::on_stage);
        let waiting = |floor: bool| {
            self.jobs
                .iter()
                .filter(|job| job.write == Write::Waiting)
                .filter(|job| floor || job.direct() || !busy_stage)
                .find(|job| matches!(job.origin, Origin::Floor { .. }) == floor)
        };
        let Some(next) = waiting(true).or_else(|| waiting(false)) else {
            return;
        };
        let (id, owner) = (next.id, owner_round(next));
        if self.main_busy() {
            if !owner {
                return;
            }
            let holders: Vec<&Job> = self.jobs.iter().filter(|job| holds_main(job)).collect();
            if !holders.iter().all(|job| preemptible(job)) {
                return;
            }
            let holders: Vec<u64> = holders.iter().map(|job| job.id).collect();
            for holder in holders {
                self.preempt(holder, out);
            }
        }
        self.respond_main(now, id, out);
    }

    /// 打断占着主线的那一件，让主人说的轮先开（施工 LV-60 乙）：主线上写好了、没开轮的记「没说出来」（主线空了再记），照被
    /// 取消处理（还在跑的打断，文字的推 `dropped`，`why` 是 `preempted`）。
    fn preempt(&mut self, id: u64, out: &mut Vec<Do>) {
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        let unsaid = job.unsaid();
        if !unsaid.is_empty() {
            self.facts.push_back(Fact::Unsaid(unsaid));
        }
        self.cancel(id, Why::Preempted, out);
    }

    /// 平台编号（「只回这几条」）：主线缓存里有的照它，文字带来的也算。
    fn msgs(&self, job: &Job, seqs: &[u64]) -> Vec<String> {
        seqs.iter()
            .filter_map(|seq| {
                self.heard.get(*seq).map(str::to_string).or_else(|| {
                    let text = job.texts().iter().find(|text| text.seq == *seq)?;
                    text.msg.clone()
                })
            })
            .collect()
    }

    /// 在主线上开轮：先登记认轮，主人直接说的先交 `Direct`。
    fn respond_main(&mut self, now: u64, id: u64, out: &mut Vec<Do>) {
        let Some(main) = self.main.clone() else {
            return;
        };
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        let mut to = targets(job);
        let msgs = self.msgs(job, &to);
        let first = job.texts().iter().map(|text| text.seq).min();
        // 收回以前写过的（施工 LV-70）、重来以前写过的（施工 LV-83）当过触发了，不能再放进 `to`。
        to.retain(|seq| !self.waits.used(*seq));
        // 场景给得了画面的先要一张（施工 LV-79），要回来了再到这里。
        if self.look_first(now, id, &main, &to, out) {
            return;
        }
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        let (ask, direct, look) = (ask(job), job.direct(), job.look);
        let round = match &job.origin {
            Origin::Floor { round, .. } => Some(*round),
            _ => None,
        };
        // 核心照序号排 `to`，画面最新、是触发条：认轮的时候也算上它。
        let lines: Vec<u64> = look.into_iter().chain(to.iter().copied()).collect();
        self.expect(id, &lines, true);
        if round.is_some() {
            for seq in &to {
                self.waits.mark_used(*seq);
            }
        }
        if let Some(job) = self.job_mut(id) {
            if round.is_some() {
                job.sent.clone_from(&to);
            }
            job.place = Place::Main;
            job.write = Write::Responding;
            job.last_event = now;
        }
        if direct && let Some(round) = round {
            out.push(Do::Think(Thought::Direct { round }));
        }
        out.push(Do::Respond {
            job: id,
            session: main,
            to,
            look,
            msgs,
            first,
            ask,
            round,
            direct,
            join: false,
        });
    }

    /// 开轮以前在认轮里登记（核心的 `turn.started` 可能比回应先到）。只带事实的不登记：它的 `turn.started` 只有 `trigger`，
    /// 和别人开的一轮长得一样，照开轮回应的 `events` 认（施工 LV-43，`events.rs`）。
    fn expect(&mut self, id: u64, to: &[u64], fresh: bool) {
        if !to.is_empty() {
            self.turns.expect(id, to.to_vec(), fresh);
        }
    }

    /// 正有一轮在跑时人又对 AI 说了一句，由这里定怎么接（施工 LV-83），每一句回一次 [`Thought::Took`]：
    ///
    /// - 还在等主线、没开轮的：开轮时一起回（施工 LV-76）；它等的那一件在调工具、也是人说话开的，并进那一件。
    /// - `quiet`（那一轮还没出声），是人说话开的：在做事（调工具）的并进去，工具不停；别的重来，由场控打断、另开一轮。
    /// - 不是人说话开的（主人自己打的字、外来的轮）、已经出声又写完了的：排在后面。
    /// - 已经出声、还在写的：并进去，照旧接着念。
    ///
    /// 主人直接说的先告诉引擎（这一轮不受一轮最多说多久的闸管，施工 LV-23）。
    pub(super) fn merge(
        &mut self,
        now: u64,
        round: u64,
        seqs: Vec<u64>,
        direct: bool,
        quiet: bool,
        out: &mut Vec<Do>,
    ) {
        self.outdate(out);
        let took = |how| Do::Think(Thought::Took { round, how });
        let work = self.work();
        let Some(job) = self.jobs.iter_mut().find(|job| job.bound(round)) else {
            out.push(took(Took::Restart));
            return;
        };
        if matches!(job.write, Write::Waiting | Write::Looking) {
            if work.is_none() {
                job.join(&seqs, direct);
            }
            out.push(took(Took::In));
            if quiet {
                // 还没去写，写的时候这一句已经在了：不用扣着。
                out.push(Do::Think(Thought::Revised { round, keep: true }));
            }
            if let Some(work) = work {
                self.join(now, work, seqs, direct, Before::Wait(None), out);
            }
            return;
        }
        let into = if quiet {
            job.voiced() && job.at_work()
        } else {
            job.write == Write::Running
        };
        if !into {
            let again = quiet && job.voiced();
            out.push(took(if again { Took::Restart } else { Took::Later }));
            return;
        }
        let id = job.id;
        out.push(took(Took::In));
        if direct {
            out.push(Do::Think(Thought::Direct { round }));
        }
        let before = if quiet {
            Before::Wait(Some(round))
        } else {
            Before::GoOn
        };
        self.join(now, id, seqs, direct, before, out);
    }

    /// 人对 AI 说了一句，场控为它开了一轮，可是以前说的那件事还在做（调工具，施工 LV-83）：不打断，这一句并进去，这一轮不用
    /// 再写；做完接着写的照后续播。没有这样的一件交回 `false`。
    pub(super) fn join_work(
        &mut self,
        now: u64,
        round: u64,
        seqs: &[u64],
        direct: bool,
        out: &mut Vec<Do>,
    ) -> bool {
        self.outdate(out);
        let Some(id) = self.work() else {
            return false;
        };
        out.push(Do::Think(Thought::Ended { round }));
        self.join(now, id, seqs.to_vec(), direct, Before::Wait(None), out);
        true
    }

    /// 人说话开的、在调工具的那一件。
    fn work(&self) -> Option<u64> {
        let work = |job: &&Job| job.voiced() && job.at_work();
        self.jobs.iter().find(work).map(|job| job.id)
    }

    /// 人又对 AI 说了一句：人说话开的、写完了还没轮到播的后续没有听过它。
    fn outdate(&mut self, out: &mut Vec<Do>) {
        for job in &mut self.jobs {
            if job.voiced() && job.write == Write::Ended {
                job.outdated(out);
            }
        }
    }

    /// 把几行并进主线上在跑的那一件：先登记认轮，再去说。
    fn join(
        &mut self,
        now: u64,
        id: u64,
        seqs: Vec<u64>,
        direct: bool,
        before: Before,
        out: &mut Vec<Do>,
    ) {
        let Some(main) = self.main.clone() else {
            return;
        };
        self.expect(id, &seqs, false);
        for seq in &seqs {
            self.waits.mark_used(*seq);
        }
        let Some(job) = self.job_mut(id) else {
            return;
        };
        job.join_in(now, seqs.clone(), before, out);
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        let round = match &job.origin {
            Origin::Floor { round, .. } => Some(*round),
            _ => None,
        };
        out.push(Do::Respond {
            job: id,
            session: main,
            msgs: self.msgs(job, &seqs),
            to: seqs,
            look: None,
            first: None,
            ask: ask(job),
            round,
            direct,
            join: true,
        });
    }

    /// 开轮的结果：成了算在跑，记下回应的 `events`，压着的 `turn.started` 照它认（施工 LV-43）；没成的重来。
    pub(super) fn responded(
        &mut self,
        now: u64,
        id: u64,
        ok: bool,
        events: Vec<u64>,
        out: &mut Vec<Do>,
    ) {
        let Some(job) = self.job_mut(id) else {
            return;
        };
        if job.write != Write::Responding {
            // 并进去的一句核心不收（施工 LV-83）：那一轮要是已经结束了，不用再等它。
            if !ok && job.join_refused(out) {
                job.finish(out);
            }
            return;
        }
        if ok {
            job.write = Write::Running;
            job.answer = events;
        } else {
            let sent = std::mem::take(&mut job.sent);
            self.waits.unmark(&sent);
            self.turns.forget(id);
            self.retry(id, out);
        }
        self.settle_parked(now, out);
    }

    /// 开轮失败：没超过次数的回去等主线，超过的收住。
    fn retry(&mut self, id: u64, out: &mut Vec<Do>) {
        let limit = self.limits.retries;
        let Some(job) = self.job_mut(id) else {
            return;
        };
        if !job.live() {
            return;
        }
        if job.cut {
            // 请求还没回就不要了（施工 LV-83 重来）：没开成正好，不再开。
            job.finish(out);
            return;
        }
        job.retries += 1;
        if job.retries > limit {
            job.fail(Why::Failed, out);
        } else {
            job.write = Write::Waiting;
            job.place = Place::None;
            // 再开时不带画面：说不准拒的就是它。
            job.look = None;
        }
    }
}

/// 占着主线：在主线上开轮、在跑，或者开轮以前在等画面。
fn holds_main(job: &Job) -> bool {
    job.write == Write::Looking
        || job.on_main() && matches!(job.write, Write::Responding | Write::Running)
}

/// 主人说的轮来了能打断它：让出场了、手里没有待播的句子（报好了的、开了轮的段都没有，`busy` 也不数它），并且不是主人
/// 直接说的。
fn preemptible(job: &Job) -> bool {
    job.yielded.is_some() && !job.counts() && !job.direct()
}
