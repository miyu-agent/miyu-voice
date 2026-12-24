//! 开轮以前先要一张现在的画面（施工 LV-79）：场景给得了画面的，主线轮到一件活时先交 [`Do::Look`]，要回来了
//! （[`crate::host::writing::In::Looked`]）再开轮。要画面的时候主线算忙，核心那一轮还没开：收回、让它停、换场景都照还没开轮的
//! 办。并进正在跑的一轮不要。

use super::job::{Job, Write};
use super::{Do, Writing};

/// 画面多久还没有回音就不等了：5 秒。要的那一头自己 1.5 秒就会说没有，这一道只防事情在路上丢了。
const LOST: u64 = 5_000;

impl Writing {
    /// 现在的场景给不给得了画面。
    pub fn set_look(&mut self, on: bool) {
        self.look = on;
    }

    /// 主线轮到 `id` 了，回的是 `to`：要先要画面的（场景给得了、这件活还没要过）交出去，交回 `true`，等回音。
    pub(super) fn look_first(
        &mut self,
        now: u64,
        id: u64,
        session: &str,
        to: &[u64],
        out: &mut Vec<Do>,
    ) -> bool {
        let look = self.look;
        let Some(job) = self.job_mut(id).filter(|job| look && !job.looked) else {
            return false;
        };
        job.write = Write::Looking;
        job.last_event = now;
        out.push(Do::Look {
            job: id,
            session: session.to_string(),
            to: to.to_vec(),
        });
        true
    }

    /// 画面回来了：接着分派（多半当场开轮；主线这时被外来的一轮占着的等它）。晚到的、那件活已经不在了的不管。
    pub(super) fn looked(&mut self, id: u64, look: Option<u64>) {
        if let Some(job) = self.job_mut(id).filter(|job| job.write == Write::Looking) {
            job.back(look);
        }
    }

    /// 很久没有回音的：当没有画面。
    pub(super) fn look_lost(&mut self, now: u64) {
        for job in &mut self.jobs {
            if job.write == Write::Looking && now.saturating_sub(job.last_event) >= LOST {
                job.back(None);
            }
        }
    }
}

impl Job {
    fn back(&mut self, look: Option<u64>) {
        (self.looked, self.look) = (true, look);
        self.write = Write::Waiting;
    }
}
