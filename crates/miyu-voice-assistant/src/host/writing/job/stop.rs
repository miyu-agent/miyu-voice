//! 一件活被人从外面打断（施工 LV-51）：核心那一轮 `turn.ended` 是 `interrupted`，而宿主自己没有打断它（场控打断、收住时
//! 有 `cut`，钟、上限收住时已经 `Failed`，让它停、换场景时活已经拿掉了）。

use voice_engine::Thought;

use super::{Born, Job, Origin, Play, Write};
use crate::host::writing::{Do, Why};

impl Job {
    /// 推来的 `turn.ended` 是被打断的，这件活自己却没被宿主打断、也没失败：是人从外面打断的。
    pub(in crate::host::writing) fn interrupted_outside(&self) -> bool {
        !self.cut && !matches!(self.write, Write::Failed(_))
    }

    /// 人从外面打断了这件活：开了轮的段交 `Stopped`（引擎停下正在播的、丢掉排着的、作废留着的，告诉宿主「收住」），段保持
    /// 绑着等那一轮交回；报好了还没开轮的撤掉；还没报好的丢掉。文字的活一轮都没开过的推 `dropped`（`stopped`）。到终态（失败，`stopped`）。
    pub(in crate::host::writing) fn stopped_outside(&mut self, out: &mut Vec<Do>) {
        for seg in &mut self.segments {
            match seg.play {
                Play::Bound(round) => out.push(Do::Think(Thought::Stopped { round })),
                Play::Reported => {
                    out.push(Do::Withdraw { id: seg.id.clone() });
                    seg.play = Play::Done;
                }
                Play::Held => {
                    if seg.born == Born::Written {
                        out.push(Do::Withdraw { id: seg.id.clone() });
                    }
                    seg.play = Play::Done;
                }
                Play::Done => {}
            }
            seg.closed = true;
        }
        if let Origin::Text(text) = &self.origin
            && !self.had_round()
        {
            out.push(Do::Dropped {
                seq: text.seq,
                why: Why::Stopped,
            });
        }
        // 记成失败（`stopped`）：收尾时不再当成「它选择不说」推一次 `dropped`。
        self.write = Write::Failed(Why::Stopped);
        self.cut = true;
    }
}
