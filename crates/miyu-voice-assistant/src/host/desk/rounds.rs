//! 头脑的事交给在写的回答（施工 LV-5、LV-9、LV-43）：场控开了一轮、并进、打断、收住、没说出来，引擎记下的一轮到头了。开轮、
//! 打断哪个会话、记什么事实都由在写的回答决定（[`crate::host::writing`]），这里只把行号换成序号、记下这一轮的当前情况（开轮时写
//! `tail`）。

use voice_engine::{Heard, LINES_MAX, Thought};
use voice_floor::{Reason, Start};

use super::{Begun, Desk, STARTS_MAX};
use crate::host::writing::{In, Over};

impl Desk {
    /// 场控开了一轮：文字的单位（含后续、主人的单位）交给在写的回答绑上那一段；别的（主人说的、不确定、安静太久、补谢）记下
    /// 当前情况，照行号对出序号、主人直接说的，交给它去分派。回的行都不在这个会话里了（换了场景）的，不开始。补谢的一轮回的是
    /// 已经回过的那几条，再 `to` 核心会拒，所以不交序号（只带事实开）。
    pub(super) fn start(&mut self, start: Start) {
        let round = start.round;
        let (seqs, speaker, words) = self.seqs(&start.lines);
        let text = matches!(
            start.reason,
            Reason::Paid | Reason::Named | Reason::Plain | Reason::Owner
        );
        let thanks = start.reason == Reason::Thanks;
        if !text && !thanks && seqs.is_empty() && !start.lines.is_empty() {
            self.journal.note(
                "start",
                serde_json::json!({"round": round, "lines_gone": start.lines}),
            );
            self.shared
                .apply(vec![crate::host::writing::Do::Think(Thought::Ended {
                    round,
                })]);
            return;
        }
        let direct = !text && !thanks && self.direct(&start.lines);
        self.begun.push_back((
            round,
            Begun {
                start: start.clone(),
                speaker,
                words,
            },
        ));
        while self.begun.len() > STARTS_MAX {
            self.begun.pop_front();
        }
        self.journal.note(
            "start",
            serde_json::json!({"round": round, "reason": format!("{:?}", start.reason), "lines": start.lines, "direct": direct}),
        );
        self.feed(In::Start {
            round,
            reason: start.reason,
            lines: start.lines,
            seqs: if thanks { Vec::new() } else { seqs },
            direct,
        });
    }

    /// 能不能向核心担保这几行是直接叫 AI 的（`session.respond` 的 `direct`，施工 LV-12）：每一行都还对得上，并且都是声音
    /// 认出来的主人、把握「确定」、判断是「对 AI 说」；有文字参与者的行、对不上的行就不担保。
    pub(super) fn direct(&self, ids: &[String]) -> bool {
        !ids.is_empty()
            && ids.iter().all(|id| {
                self.lines
                    .iter()
                    .any(|booked| booked.id == *id && booked.direct)
            })
    }

    /// 正有一轮在跑时人又对 AI 说了几行：怎么接由在写的回答定（施工 LV-83；并进去的不带 `tail`：核心留着这一轮原来那一句）。
    pub(super) fn merge(&mut self, round: u64, ids: &[String], quiet: bool) {
        let (seqs, _, _) = self.seqs(ids);
        if seqs.is_empty() {
            // 换了会话，那一句不在了：场控不用为它扣着。
            let how = voice_floor::Took::In;
            self.shared.apply(vec![
                crate::host::writing::Do::Think(Thought::Took { round, how }),
                crate::host::writing::Do::Think(Thought::Revised { round, keep: true }),
            ]);
            return;
        }
        // 还没去写的，写的时候一起回：那时的当前情况照全部几句算（施工 LV-84）。
        if let Some((_, begun)) = self.begun.iter_mut().rev().find(|(of, _)| *of == round)
            && begun.start.lines.len() < LINES_MAX
        {
            begun.start.lines.extend_from_slice(ids);
        }
        let direct = self.direct(ids);
        self.feed(In::Merge {
            round,
            seqs,
            direct,
            quiet,
        });
    }

    /// 打断（人声、「对它说」打开）：带着听到了哪里交给在写的回答（还在跑的那件活自己那条线才打断）。
    pub(super) fn interrupt(&mut self, round: u64, heard: Heard) {
        self.feed(In::Over {
            round,
            how: Over::Interrupted { heard },
        });
    }

    /// 引擎记下一轮到头了：正常结束的、收住的（先收到过 [`super::Work::Cancel`]）交给在写的回答；被打断的已经经
    /// [`super::Work::Interrupt`] 交过了。
    pub(super) fn over(&mut self, round: u64, cut: bool) {
        let how = if self.cancelled.remove(&round) {
            Over::Cancelled
        } else if cut {
            return;
        } else {
            Over::Ended
        };
        self.feed(In::Over { round, how });
    }

    /// 场控开的那一轮记下的当前情况。
    pub(super) fn begun(&self, round: u64) -> Option<&Begun> {
        self.begun
            .iter()
            .rev()
            .find(|(of, _)| *of == round)
            .map(|(_, begun)| begun)
    }
}
