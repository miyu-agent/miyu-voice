//! 并进（施工 LV-37，实现方案 3.3）：那件活在主线上跑的直接并进；在支线上的先抄分叉点以后的几行，抄完再并进。

use voice_engine::Thought;

use super::super::job::{Place, Write};
use super::super::{Do, Writing};
use super::ask;

impl Writing {
    /// 场控说并进：那件活在主线上跑的直接并进；在支线上的先抄分叉点以后的几行，抄完再并进。
    pub(in crate::host::writing) fn merge(
        &mut self,
        round: u64,
        seqs: Vec<u64>,
        direct: bool,
        out: &mut Vec<Do>,
    ) {
        let main = self.main.clone();
        let Some(job) = self
            .jobs
            .iter()
            .find(|job| job.bound(round) && job.write == Write::Running)
        else {
            return;
        };
        let id = job.id;
        // 主人直接说的并进先告诉引擎（这一轮不受一轮最多说多久的闸管，施工 LV-23）。
        if direct {
            out.push(Do::Think(Thought::Direct { round }));
        }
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
                    round: Some(round),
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

    /// 抄完了（或者不用抄）：照支线序号并进支线上那一轮。
    pub(super) fn join_lane(&mut self, id: u64, seqs: &[u64], direct: bool, out: &mut Vec<Do>) {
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
            round: None,
            direct,
            join: true,
        });
    }
}
