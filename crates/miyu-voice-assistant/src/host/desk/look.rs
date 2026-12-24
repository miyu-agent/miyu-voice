//! 开一轮以前，向打开场景的包要一张现在的画面（施工 LV-79）：场景带了 `look` 才要，调那个包（`notify` 那个名字）的 `look`，
//! 最多等 [`WAIT`]。画面从哪里来、怎么记进会话是那个包的事，这里只拿回它记进去的序号（没有新的画面、拿不到都是没有），交给
//! [`Rounds`](crate::host::round::Rounds)，由它放进这一轮的 `to`。
//!
//! 在单独的线程上等：调核心的那一头照旧做别的事，等的时候来的收回、让它停、换场景都轮得到。超时以后才来的回应没有人收。

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Desk, Work, lock};

/// 等画面最多多久。
const WAIT: Duration = Duration::from_millis(1_500);

impl Desk {
    /// 第 `round` 轮要开了，回的是 `to`：要一张画面，拿到（拿不到）交回去接着开。
    ///
    /// 核心把序号最大的那一条当这一轮的触发条，画面是刚记的，触发条总是它。所以只有回的全是主人说的，才向那个包说明
    /// （`owner`），由它把画面记成主人的；一条都不是（只带事实开的轮）、混了别人的都不说：说错了等于让别人冒充主人。
    pub(super) fn look(&mut self, round: u64, to: &[u64]) {
        let scene = lock(&self.shared.scene).clone().filter(|_| self.looks);
        let Some((scene, work)) = scene.zip(self.shared.work.get().cloned()) else {
            return self.feed(|rounds| rounds.looked(round, None));
        };
        let (session, venue, name) = (scene.session, scene.venue, scene.notify);
        let mut params = json!({"session": session, "venue": venue});
        if self.all_owner(to) {
            params["owner"] = true.into();
        }
        let request = json!({"name": name, "method": "look", "params": params});
        let (core, journal) = (self.core.clone(), Arc::clone(&self.journal));
        let asked = std::thread::Builder::new()
            .name("look".to_string())
            .spawn(move || {
                let started = Instant::now();
                let answer = core.call_within("bus.call", request, WAIT);
                let ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                let (look, note) = match &answer {
                    Ok(answer) => read(answer),
                    Err(error) => (
                        None,
                        json!({"reason": error.reason, "message": error.message}),
                    ),
                };
                journal.note("look", json!({"round": round, "ms": ms, "got": note}));
                let _ = work.send(Work::Looked { round, look });
            });
        if let Err(error) = asked {
            self.journal.note(
                "look",
                json!({"round": round, "got": {"message": error.to_string()}}),
            );
            self.feed(|rounds| rounds.looked(round, None));
        }
    }

    /// 这几条全是主人说的（一条都没有的不算）。
    fn all_owner(&self, to: &[u64]) -> bool {
        let owner = |seq: &u64| {
            self.lines
                .values()
                .any(|booked| booked.seq == *seq && booked.owner)
        };
        !to.is_empty() && to.iter().all(owner)
    }
}

/// 回应里画面的序号，和记进日志的那一格：拿到了、和上一张一样（`same`，没有重新放）、现在没有，分开记。
fn read(answer: &Value) -> (Option<u64>, Value) {
    match answer["seq"].as_u64() {
        Some(seq) => (Some(seq), json!({"seq": seq})),
        None if answer["same"] == true => (None, json!("same")),
        None => (None, json!("none")),
    }
}
