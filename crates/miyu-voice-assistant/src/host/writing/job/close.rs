//! 一件活的段收尾、报好（施工 LV-37，LV-51 从 `job.rs` 拆出来的）。

use super::{Born, Class, Job, Play, Segment};
use crate::host::writing::Do;
use voice_engine::Thought;

impl Job {
    /// 开着的段收尾：半句切出来；没有一句的撤掉（文字的头一段）或者丢掉（场控还不知道的后续）；报好了的等开轮时补
    /// `Ended`；开了轮的交 `Ended`（手里的播完就收尾）。
    pub(super) fn close_open(&mut self, out: &mut Vec<Do>) {
        let Some(seg) = self
            .segments
            .last_mut()
            .filter(|seg| !seg.closed && seg.play != Play::Done)
        else {
            return;
        };
        seg.closed = true;
        if matches!(seg.play, Play::Held) {
            let rest = seg.splitter.finish();
            if rest.iter().any(|sentence| speaks(sentence)) {
                self.speakable(out);
            }
        }
        let latest = self.latest();
        let Some(seg) = self.segments.last_mut() else {
            return;
        };
        match seg.play {
            // 等着换不换（施工 LV-83）。
            Play::Held if seg.heard < latest => {}
            Play::Held => {
                if seg.born == Born::Written {
                    out.push(Do::Withdraw { id: seg.id.clone() });
                }
                seg.play = Play::Done;
            }
            Play::Bound(round) => out.push(Do::Think(Thought::Ended { round })),
            Play::Reported | Play::Done => {}
        }
    }
}

/// 报好一段：后续先建再报；交回报了没有（报过的不再报）。
pub(super) fn report(seg: &mut Segment, class: Class, out: &mut Vec<Do>) -> bool {
    if seg.play != Play::Held {
        return false;
    }
    seg.play = Play::Reported;
    if seg.born == Born::Fresh {
        out.push(Do::Follow {
            id: seg.id.clone(),
            class,
        });
    }
    out.push(Do::Ready { id: seg.id.clone() });
    true
}

/// 切出来的一句有没有要念的字：去掉括号旁白还有字（`voice_engine::speaks`），并且念得出来。
pub(super) fn speaks(sentence: &str) -> bool {
    voice_engine::speaks(sentence) && crate::host::parts::speakable(sentence).is_some()
}
