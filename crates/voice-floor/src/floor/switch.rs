//! 换了会话（施工 LV-11，[`crate::Event::Switch`]）。
//!
//! 1. 正在播的立刻停，正在跑的一轮打断，排着的句子丢掉：和「让它停」相同（交出「停下」「打断这一轮」和听到了哪里），
//!    原因记成 [`crate::Why::Switch`]。被打断的那一轮不看致谢（它属于旧的会话）。
//! 2. 不设「让它停」之后的那段时间；切换以前已经在的也清掉。
//! 3. 忘掉旧会话的一切：等着回的行（对它说的、等着请宿主写的文字、排着的单位、不确定的语音）、欠着没补的致谢、上一轮怎么结
//!    束的、聊得正热、不确定和安静了很久的冷却（翻倍、上一轮结束和开始的时间）、最近一条文字的时间。
//!    房间里实际发生的事照旧：人声什么时候停的、AI 的声音什么时候停的（间隔表照旧从它们算，换会话不会出现零间隔）、
//!    主动还是保守、正在说的人声、压低着的音量。配置、钟、随机数、轮的编号也照旧。
//! 4. 「安静了很久」从切换的时刻重新数；「当前情况」里的安静时长不早于切换的时刻。
//! 5. 切换时有人正在说话：这一句照常听完，算新会话里的话；压低的音量照现有的规则在人声结束时恢复。
//! 6. 切换以后才到的、属于旧的一轮的事件（开始、句子、工具、结束、开始播、播完、被停）：不交任何动作，只记一笔
//!    （原因 [`crate::Why::Switch`]），不算不合常理。
//! 7. 切换带的「普通的文字要离 AI 上次说完多久」（施工 LV-17）在这一刻换上，没带的回到配置里的数，到下一次切换为止。
//!    普通的文字什么时候能开始每次都现算，没有照旧的数算好留着的时刻。别的种类的规则不看它。
//! 8. 切换带的「一轮最多说多久」（施工 LV-23）也在这一刻换上，没带的没有这道闸，到下一次切换为止。

use super::start::Pending;
use super::voice::Cause;
use super::{DONE_MAX, Floor, note, push_capped};
use crate::{Action, Previous, What, Why};

impl Floor {
    pub(super) fn switch(
        &mut self,
        now: u64,
        plain_after: Option<u64>,
        speak_max: Option<u64>,
        out: &mut Vec<Action>,
    ) {
        // 旧的一轮停掉的、排着的句子：之后迟到的播放事件认得出来。
        let mut old: Vec<u64> = self.playing.iter().map(|playing| playing.id).collect();
        if let Some(round) = self.round.as_mut() {
            old.extend(round.queue.iter().map(|queued| queued.id));
            round.owed.clear();
        }
        // 留着的轮（施工 LV-47）也属于旧的会话：一起作废，不看致谢。
        for round in &mut self.parked {
            old.extend(round.queue.iter().map(|queued| queued.id));
            round.owed.clear();
        }
        for id in old {
            push_capped(&mut self.old_ids, id, DONE_MAX);
        }
        self.drop_parked(now, None, Why::Switch, out);
        if self.playing.is_some() || self.round.is_some() {
            self.cut_off(now, Cause::Switch, out);
        } else {
            note(out, What::Ignore, Why::Switch, 0);
        }
        self.switched = self.rounds;
        self.switched_at = Some(now);
        self.born = Some(now);
        self.hush_until = None;
        self.pending = Pending::default();
        self.heard.clear();
        self.previous = Previous::Nothing;
        self.wait = None;
        self.hot_mark = None;
        self.last_text = None;
        self.doubled = [0; 2];
        self.kind_end = [None; 2];
        self.unsure_start = None;
        self.plain_after = plain_after;
        self.speak_max = speak_max.filter(|max| *max > 0);
    }

    /// 编号是 `round` 的轮是不是换会话以前的。
    pub(super) fn old_round(&self, round: u64) -> bool {
        round <= self.switched
    }

    /// 这一句是不是换会话时停掉、丢掉的。
    pub(super) fn old_sentence(&self, id: u64) -> bool {
        self.old_ids.contains(&id)
    }
}

#[cfg(test)]
mod tests;
