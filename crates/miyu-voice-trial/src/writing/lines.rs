//! 线（施工 LV-37，实现方案 3.3）：主线忙不忙、写着几条支线、分派、分叉一条支线的四小步（分叉、订阅、抄、开轮）、抄哪些、
//! 序号对照、并进。
//!
//! 探针（附二第 2 条）：继承来的旁听（序号不大于分叉点）直接用主线序号开轮，分叉点以后才记的先抄进支线、用抄回来的支线序号；
//! 认轮看推来的 `turn.started` 的 `triggers`（每条线自己的序号），不看开轮回应的 `events[0]`。

use voice_engine::Thought;

use super::job::{Job, Origin, Place, Write};
use super::{Ask, Do, Line, Why, Writing};
use crate::turns::Turns;

/// 一条支线。
#[derive(Debug, Clone)]
pub(super) struct Lane {
    pub(super) session: String,
    /// 分叉点。
    upto: u64,
    /// 抄进去的：主线序号 → 支线序号。
    map: Vec<(u64, u64)>,
}

/// 一件活要回的主线序号。
fn targets(job: &Job) -> Vec<u64> {
    match &job.origin {
        Origin::Text(text) => vec![text.seq],
        Origin::Floor { seqs, .. } => seqs.clone(),
        Origin::Foreign => Vec::new(),
    }
}

fn ask(job: &Job) -> Ask {
    match &job.origin {
        Origin::Text(text) => Ask::Text(text.class),
        Origin::Floor { reason, .. } => Ask::Floor(*reason),
        Origin::Foreign => Ask::Floor(voice_floor::Reason::Addressed),
    }
}

impl Writing {
    /// 主线忙：有活在主线上开轮、在跑（含外来的轮）。
    pub(super) fn main_busy(&self) -> bool {
        self.jobs
            .iter()
            .any(|job| job.on_main() && matches!(job.write, Write::Responding | Write::Running))
    }

    /// 写着的支线有几条（在分叉、开轮、跑着的）。
    pub(super) fn lanes_writing(&self) -> usize {
        self.jobs
            .iter()
            .filter(|job| matches!(job.place, Place::Lane(_)) && job.live())
            .count()
    }

    /// 分派：场控开的活先（照先后），再文字的活（照先后，排在前面的分不到线后面的也等）。主线空着用主线；不然写着的支线不到
    /// 上限（文字 `lanes_text`、场控开的 `lanes_floor`）就分叉。
    pub(super) fn dispatch(&mut self, now: u64, out: &mut Vec<Do>) {
        if self.main.is_none() {
            return;
        }
        loop {
            let waiting = |floor: bool| {
                self.jobs
                    .iter()
                    .filter(|job| job.write == Write::Waiting)
                    .find(|job| matches!(job.origin, Origin::Floor { .. }) == floor)
                    .map(|job| job.id)
            };
            let Some((id, floor)) = waiting(true)
                .map(|id| (id, true))
                .or_else(|| waiting(false).map(|id| (id, false)))
            else {
                return;
            };
            if !self.main_busy() {
                self.respond_main(now, id, out);
                continue;
            }
            let cap = if floor {
                self.limits.lanes_floor
            } else {
                self.limits.lanes_text
            };
            if self.lanes_writing() >= cap {
                return;
            }
            if let Some(job) = self.job_mut(id) {
                job.place = Place::Lane(None);
                job.write = Write::Forking;
                job.last_event = now;
                out.push(Do::Fork { job: id });
            }
        }
    }

    /// 平台编号（「只回这几条」）：主线缓存里有的照它，文字带来的也算。
    fn msgs(&self, job: &Job, seqs: &[u64]) -> Vec<String> {
        seqs.iter()
            .filter_map(|seq| {
                self.heard
                    .get(*seq)
                    .and_then(|line| line.msg.clone())
                    .or_else(|| match &job.origin {
                        Origin::Text(text) if text.seq == *seq => text.msg.clone(),
                        _ => None,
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
        let to = targets(job);
        let msgs = self.msgs(job, &to);
        let (ask, direct) = (ask(job), job.direct());
        let round = match &job.origin {
            Origin::Floor { round, .. } => Some(*round),
            _ => None,
        };
        self.expect(&main, id, &to, true);
        if let Some(job) = self.job_mut(id) {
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
            msgs,
            ask,
            direct,
            join: false,
        });
    }

    /// 开轮以前在那条线的认轮里登记（核心的 `turn.started` 可能比回应先到）。
    fn expect(&mut self, session: &str, id: u64, to: &[u64], fresh: bool) {
        if let Some(turns) = self.turns.get_mut(session) {
            if to.is_empty() {
                turns.expect_facts(id);
            } else {
                turns.expect(id, to.to_vec(), fresh);
            }
        }
    }

    /// 分叉成了：记下支线、订阅它。
    pub(super) fn forked(&mut self, id: u64, lane: String, upto: u64, out: &mut Vec<Do>) {
        let Some(job) = self.job_mut(id).filter(|job| job.write == Write::Forking) else {
            return;
        };
        job.place = Place::Lane(Some(lane.clone()));
        job.write = Write::Subscribing;
        let mut turns = Turns::default();
        turns.follow(&lane);
        self.turns.insert(lane.clone(), turns);
        self.lanes.push(Lane {
            session: lane.clone(),
            upto,
            map: Vec::new(),
        });
        out.push(Do::Subscribe {
            job: id,
            lane,
            after: upto,
        });
    }

    fn lane_of(&self, id: u64) -> Option<&Lane> {
        let job = self.jobs.iter().find(|job| job.id == id)?;
        let Place::Lane(Some(session)) = &job.place else {
            return None;
        };
        self.lanes.iter().find(|lane| lane.session == *session)
    }

    /// 要抄进支线的：分叉点以后的旁听最近 `copy_max` 条，`seqs` 里分叉点以后的一定在（缓存里没有的用文字带来的），照先后；
    /// 抄过的不再抄。
    fn to_copy(&self, id: u64, seqs: &[u64], recent: bool) -> Vec<Line> {
        let (Some(lane), Some(job)) = (self.lane_of(id), self.jobs.iter().find(|job| job.id == id))
        else {
            return Vec::new();
        };
        let mut lines = if recent {
            self.heard.after(lane.upto, self.limits.copy_max)
        } else {
            Vec::new()
        };
        for seq in seqs.iter().filter(|seq| **seq > lane.upto) {
            if lines.iter().any(|line| line.seq == *seq) {
                continue;
            }
            let found = self.heard.get(*seq).cloned().or_else(|| match &job.origin {
                Origin::Text(text) if text.seq == *seq => Some(Line {
                    seq: *seq,
                    text: text.content.clone(),
                    external: text.external.clone().unwrap_or_default(),
                    name: Some(text.name.clone()),
                    msg: text.msg.clone(),
                }),
                _ => None,
            });
            lines.extend(found);
        }
        lines.retain(|line| !lane.map.iter().any(|(main, _)| *main == line.seq));
        lines.sort_by_key(|line| line.seq);
        lines
    }

    /// 订阅的结果：成了就抄（没有要抄的直接开轮），没成的重来。
    pub(super) fn subscribed(&mut self, id: u64, ok: bool, out: &mut Vec<Do>) {
        if !self
            .jobs
            .iter()
            .any(|job| job.id == id && job.write == Write::Subscribing)
        {
            return;
        }
        if !ok {
            self.drop_lane(id, false, out);
            self.retry(id, out);
            return;
        }
        let seqs = self
            .jobs
            .iter()
            .find(|job| job.id == id)
            .map(targets)
            .unwrap_or_default();
        let lines = self.to_copy(id, &seqs, true);
        let lane = self.lane_of(id).map(|lane| lane.session.clone());
        if let Some(job) = self.job_mut(id) {
            job.write = Write::Copying;
        }
        match lane {
            Some(lane) if !lines.is_empty() => out.push(Do::Copy {
                job: id,
                lane,
                lines,
            }),
            _ => self.respond_lane(id, out),
        }
    }

    /// 抄完了：记下序号对照；在抄的开轮，等着并进的并进。
    pub(super) fn copied(&mut self, id: u64, pairs: &[(u64, u64)], out: &mut Vec<Do>) {
        let session = self.lane_of(id).map(|lane| lane.session.clone());
        if let Some(lane) = self
            .lanes
            .iter_mut()
            .find(|lane| Some(&lane.session) == session.as_ref())
        {
            lane.map.extend_from_slice(pairs);
        }
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) else {
            return;
        };
        match job.write {
            Write::Copying => self.respond_lane(id, out),
            Write::Running => {
                if let Some((seqs, direct)) = job.merge.take() {
                    self.join_lane(id, &seqs, direct, out);
                }
            }
            _ => {}
        }
    }

    /// 主线序号换成支线里的：不大于分叉点的原样（继承来的旁听），大于的照抄进去的对照；对不上的不要。
    fn lane_seqs(&self, id: u64, seqs: &[u64]) -> Vec<u64> {
        let Some(lane) = self.lane_of(id) else {
            return Vec::new();
        };
        seqs.iter()
            .filter_map(|seq| {
                if *seq <= lane.upto {
                    Some(*seq)
                } else {
                    lane.map
                        .iter()
                        .find(|(main, _)| main == seq)
                        .map(|(_, at)| *at)
                }
            })
            .collect()
    }

    /// 在支线上开轮：要回的一条都对不上的算失败。
    fn respond_lane(&mut self, id: u64, out: &mut Vec<Do>) {
        let Some(job) = self.jobs.iter().find(|job| job.id == id) else {
            return;
        };
        let wanted = targets(job);
        let to = self.lane_seqs(id, &wanted);
        let msgs = self.msgs(job, &wanted);
        let (ask, direct) = (ask(job), job.direct());
        let round = match &job.origin {
            Origin::Floor { round, .. } => Some(*round),
            _ => None,
        };
        let Some(lane) = self.lane_of(id).map(|lane| lane.session.clone()) else {
            return;
        };
        if !wanted.is_empty() && to.is_empty() {
            self.drop_lane(id, true, out);
            self.retry(id, out);
            return;
        }
        self.expect(&lane, id, &to, true);
        if let Some(job) = self.job_mut(id) {
            job.write = Write::Responding;
        }
        if direct && let Some(round) = round {
            out.push(Do::Think(Thought::Direct { round }));
        }
        out.push(Do::Respond {
            job: id,
            session: lane,
            to,
            msgs,
            ask,
            direct,
            join: false,
        });
    }

    /// 开轮的结果：成了算在跑；没成的（支线的退订）重来。
    pub(super) fn responded(&mut self, id: u64, ok: bool, out: &mut Vec<Do>) {
        let Some(job) = self
            .job_mut(id)
            .filter(|job| job.write == Write::Responding)
        else {
            return;
        };
        if ok {
            job.write = Write::Running;
            return;
        }
        let session = job.session(None);
        if let Some(turns) = session
            .as_ref()
            .or(self.main.as_ref())
            .and_then(|session| self.turns.get_mut(session))
        {
            turns.forget(id);
        }
        if session.is_some() {
            self.drop_lane(id, true, out);
        }
        self.retry(id, out);
    }

    /// 去掉这件活的支线（订阅过的退订）。
    fn drop_lane(&mut self, id: u64, subscribed: bool, out: &mut Vec<Do>) {
        let Some(session) = self.lane_of(id).map(|lane| lane.session.clone()) else {
            return;
        };
        self.lanes.retain(|lane| lane.session != session);
        self.turns.remove(&session);
        if subscribed {
            out.push(Do::Unsubscribe { session });
        }
    }

    /// 分叉、订阅、开轮失败：没超过次数的回去等线，超过的收住。
    pub(super) fn retry(&mut self, id: u64, out: &mut Vec<Do>) {
        let limit = self.limits.retries;
        let Some(job) = self.job_mut(id) else {
            return;
        };
        if !job.live() {
            return;
        }
        job.retries += 1;
        if job.retries > limit {
            job.fail(Why::Failed, out);
        } else {
            job.write = Write::Waiting;
            job.place = Place::None;
        }
    }

    /// 场控说并进：那件活在主线上跑的直接并进；在支线上的先抄分叉点以后的几行，抄完再并进。
    pub(super) fn merge(&mut self, round: u64, seqs: Vec<u64>, direct: bool, out: &mut Vec<Do>) {
        let main = self.main.clone();
        let Some(job) = self
            .jobs
            .iter()
            .find(|job| job.bound(round) && job.write == Write::Running)
        else {
            return;
        };
        let id = job.id;
        match job.place.clone() {
            Place::Main => {
                let Some(main) = main else {
                    return;
                };
                let msgs = self.msgs(job, &seqs);
                let ask = ask(job);
                self.expect(&main, id, &seqs, false);
                out.push(Do::Respond {
                    job: id,
                    session: main,
                    to: seqs,
                    msgs,
                    ask,
                    direct,
                    join: true,
                });
            }
            Place::Lane(Some(lane)) => {
                let lines = self.to_copy(id, &seqs, false);
                if lines.is_empty() {
                    self.join_lane(id, &seqs, direct, out);
                } else if let Some(job) = self.job_mut(id) {
                    job.merge = Some((seqs, direct));
                    out.push(Do::Copy {
                        job: id,
                        lane,
                        lines,
                    });
                }
            }
            _ => {}
        }
    }

    fn join_lane(&mut self, id: u64, seqs: &[u64], direct: bool, out: &mut Vec<Do>) {
        let to = self.lane_seqs(id, seqs);
        let (Some(lane), Some(job)) = (
            self.lane_of(id).map(|lane| lane.session.clone()),
            self.jobs.iter().find(|job| job.id == id),
        ) else {
            return;
        };
        if to.is_empty() {
            return;
        }
        let msgs = self.msgs(job, seqs);
        let ask = ask(job);
        self.expect(&lane, id, &to, false);
        out.push(Do::Respond {
            job: id,
            session: lane,
            to,
            msgs,
            ask,
            direct,
            join: true,
        });
    }
}
