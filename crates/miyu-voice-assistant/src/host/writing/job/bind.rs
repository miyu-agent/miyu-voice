//! 一件活的段绑上场控的轮、收住（施工 LV-37，从 `job.rs` 拆出来的）。

use voice_engine::Thought;

use super::{Born, Item, Job, Origin, Play, Write};
use crate::host::writing::{Do, Text, Why};

impl Job {
    /// 场控开了轮、回的是 `id`：报好了的段绑上，照先后交出存着的（主人直接说的先 `Direct`，再 `Started`、字和语音，已经收尾
    /// 的再 `Ended`）。不是这件活的交回 `false`。
    pub(in crate::host::writing) fn bind(
        &mut self,
        id: &str,
        round: u64,
        out: &mut Vec<Do>,
    ) -> bool {
        let direct = self.direct();
        let Some(seg) = self
            .segments
            .iter_mut()
            .find(|seg| seg.id == id && seg.play == Play::Reported)
        else {
            return false;
        };
        seg.play = Play::Bound(round);
        seg.round = Some(round);
        seg.started = true;
        if direct {
            out.push(Do::Think(Thought::Direct { round }));
        }
        out.push(Do::Think(Thought::Started { round }));
        for item in seg.items.drain(..) {
            match item {
                Item::Text(text) => out.push(Do::Think(Thought::Text { round, text })),
                Item::Voice(text, clip) => out.push(Do::Voice { round, text, clip }),
                Item::Next => out.push(Do::Think(Thought::Next { round })),
            }
        }
        if seg.closed {
            out.push(Do::Think(Thought::Ended { round }));
        }
        true
    }

    /// 场控开的轮还没去请求模型，又有人对它说了话（施工 LV-76）：开轮时连这几行一起回；每一行都是主人直接说的才向核心
    /// 担保是主人直接说的。
    pub(in crate::host::writing) fn join(&mut self, more: &[u64], owner: bool) {
        if let Origin::Floor { seqs, direct, .. } = &mut self.origin {
            seqs.extend(more);
            *direct &= owner;
        }
    }

    /// 收住：没开轮的段撤掉（场控知道的才撤），开了轮的收尾；文字的推 `dropped`。
    pub(in crate::host::writing) fn fail(&mut self, why: Why, out: &mut Vec<Do>) {
        self.write = Write::Failed(why);
        self.cut = true;
        for seg in &mut self.segments {
            match seg.play {
                Play::Held | Play::Reported => {
                    if seg.born == Born::Written || seg.play == Play::Reported {
                        out.push(Do::Withdraw { id: seg.id.clone() });
                    }
                    seg.play = Play::Done;
                }
                Play::Bound(round) if !seg.closed => {
                    seg.closed = true;
                    out.push(Do::Think(Thought::Ended { round }));
                }
                Play::Bound(_) | Play::Done => {}
            }
        }
        self.drop_texts(why, out);
    }

    /// 收回（施工 LV-70）：这几条交回去等下一次请，这件活写的不要了。场控已经把头一段从队里拿掉了（开了轮的那一轮正在打断），
    /// 只撤后面报好了的段；开了轮的段等引擎报那一轮到头（没说出来的字那时记）。
    pub(in crate::host::writing) fn take_back(&mut self, out: &mut Vec<Do>) -> Vec<Text> {
        self.write = Write::Failed(Why::Late);
        self.cut = true;
        for seg in &mut self.segments {
            if seg.play == Play::Reported && seg.born == Born::Fresh {
                out.push(Do::Withdraw { id: seg.id.clone() });
            }
            if matches!(seg.play, Play::Held | Play::Reported) {
                seg.play = Play::Done;
            }
            seg.closed = true;
        }
        match &mut self.origin {
            Origin::Text(texts) => std::mem::take(texts),
            Origin::Floor { .. } | Origin::Foreign { .. } => Vec::new(),
        }
    }
}
