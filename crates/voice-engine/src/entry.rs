//! 交给记录（[`crate::Log`]）的一条条结构化的记录。

use voice_floor::{Note, Verdict};

/// 一条记录。
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// 场控记的一笔（做了什么、为什么、等了多久）。
    Floor(Note),
    /// 一段话判断完了：记成了哪一行、谁说的、说了什么、对谁说、依据。
    Judged {
        /// 头脑交回的行的编号。
        line: String,
        /// 说话人。
        speaker: String,
        /// 说了什么（施工 LV-9：字幕用）。
        text: String,
        /// 判断。
        verdict: Verdict,
    },
    /// 一轮开始了、结束了（施工 LV-9：字幕用）。由场控的那几笔（开始、打断、结束）拼出来，结束时再看这一轮有没有交给场控过句子。
    Round {
        /// 哪一轮。
        round: u64,
        /// 怎么了。
        state: RoundState,
    },
    /// 这一句带了禁词，不念、不上字幕（施工 LV-14）。不记它的字和命中的词。
    Withheld {
        /// 哪一轮。
        round: u64,
        /// 哪一句。
        id: u64,
        /// 命中的是整理过的词表里的第几个（从 0 数）。
        word: usize,
    },
    /// 这一轮说到了场景定的一轮最多说多久，收住了（施工 LV-23）。紧接着是这一轮被打断的那几笔。
    Capped {
        /// 哪一轮。
        round: u64,
        /// 这一轮播出去的声音加起来多少毫秒。
        spoken: u64,
        /// 没念的句子有几句（排着的、还在合成的；模型还没写完的不算）。
        dropped: usize,
    },
    /// 换了一份禁词（施工 LV-14）：有几个词（不记词本身）。
    Banned {
        /// 几个词。
        words: usize,
    },
    /// 一句开始播了（嘴报的「开始播了」，施工 LV-9）。
    Saying {
        /// 哪一轮。
        round: u64,
        /// 哪一句。
        id: u64,
        /// 头脑写的原文（字幕用，施工 LV-12；念的时候另过「念得出来」的转换）。
        text: String,
        /// 时长（毫秒）。
        duration: u64,
    },
    /// 开始播了的那一句播完了，或者被停了、出错了（施工 LV-9）。
    Said {
        /// 哪一轮。
        round: u64,
        /// 哪一句。
        id: u64,
        /// 完整播完了没有。
        finished: bool,
    },
    /// 开始播了的那一句被人声打断，停下但留着（施工 LV-47）：那个人没有说出字来的，之后同一句会从头再播（再记一次
    /// [`Entry::Saying`]）；说了话的，这一轮作废，不再播（施工 LV-76）。
    Held {
        /// 哪一轮。
        round: u64,
        /// 哪一句。
        id: u64,
    },
    /// 麦克风这一头认出来的一句是让它停的说法（施工 LV-47）：照「让它停」处理，不为它开一轮。
    HushHeard {
        /// 这一行的编号。
        line: String,
    },
    /// 认字说不清楚，或者没有字：不记台本、不交场控。
    Unclear {
        /// 哪一段。
        piece: u64,
    },
    /// 认不了。
    Unheard {
        /// 哪一段。
        piece: u64,
        /// 认字交回的说明。
        error: String,
    },
    /// 这一句没有可念的（「念得出来」的转换交回了没有），或者是切句时认出来的来源行（施工 LV-72），不合成。
    Unspeakable {
        /// 哪一轮。
        round: u64,
        /// 这一句有多少个字。
        chars: usize,
    },
    /// 这一句去掉括号里的旁白以后没有要念的字了（施工 LV-21）：不合成、不念、不上字幕、不交场控。不记它的字。
    Aside {
        /// 哪一轮。
        round: u64,
        /// 这一句原来有多少个字。
        chars: usize,
    },
    /// 合成失败了一句：跳过。
    SynthFailed {
        /// 哪一轮。
        round: u64,
        /// 哪一句。
        id: u64,
        /// 合成交回的说明。
        error: String,
    },
    /// 合成连着失败到了上限：这一轮剩下的不合成。
    Muted {
        /// 哪一轮。
        round: u64,
    },
    /// 嘴播一句出错了。
    PlayFailed {
        /// 哪一句。
        id: u64,
        /// 嘴交回的说明。
        error: String,
    },
    /// 有上限的地方满了，丢了最旧的。
    Lost {
        /// 哪里。
        what: Lost,
        /// 丢了几件。
        count: usize,
    },
    /// 晚到的、过期的结果：认出来是过期的，丢掉。
    Stale {
        /// 哪一种。
        what: Stale,
    },
}

/// 一轮怎么了（[`Entry::Round`]）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundState {
    /// 开始了。
    Started,
    /// 正常结束了，交给场控过句子。
    Ended,
    /// 被打断了（人声、「让它停」、「对它说」打开）。
    Interrupted,
    /// 正常结束了，一句都没有交给场控（它选择不说）。
    Silent,
}

/// 哪里满了。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// 等认字的片段（心脏里，最多 [`crate::EngineConfig::pieces_max`] 段）。
    Piece,
    /// 「说」的流水线上的句子。
    Sentence,
    /// 运行时：进来的声音。
    Audio,
    /// 运行时：交给心脏的消息。
    Inbox,
    /// 运行时：排着认字的片段。
    Recognize,
    /// 运行时：排着合成的句子。
    Synthesize,
    /// 运行时：排着播的段。
    Play,
}

/// 哪一种过期的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stale {
    /// 认出来的字：那一段已经丢了、或者已经认过了。
    Transcript,
    /// 头脑的事件：不是正在说的那一轮（被打断了、结束了、没开始过）。
    Brain,
    /// 合成好的句子：那一轮被打断了，或者那一句已经不在流水线上。
    Synthesized,
    /// 嘴的事件：不是正在播的那一句（停下了的、别人的）。
    Mouth,
    /// 声音已经有了的一句（施工 LV-12）：那一轮已经被打断、结束了，或者不是正在说的那一轮。不播。
    Voice,
}
