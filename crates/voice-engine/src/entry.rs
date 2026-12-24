//! 交给记录（[`crate::Log`]）的一条条结构化的记录。

use voice_turn::{Action, Event};

/// 一条记录。
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// 「什么时候说」（`voice-turn`）收到的一件事，和它要做的几件：为什么开口、为什么停，照它看。
    Turn {
        /// 来了什么。
        event: Event,
        /// 要做什么，照先后。
        actions: Vec<Action>,
    },
    /// 一段话认完了：记成了哪一行、谁说的、说了什么（施工 LV-9：字幕用）、是不是叫了 AI 或者按了键。
    Judged {
        /// 这一行的编号。
        line: u64,
        /// 说话人。
        speaker: String,
        /// 说了什么。
        text: String,
        /// 叫了名字。
        named: bool,
        /// 按了「对它说」以后的第一句。
        pressed: bool,
    },
    /// 人声一直没有断的最长记录又长了：这当中它不会开口。背景音乐把人声检测顶住的时候，这个数会一直涨。
    Longest {
        /// 多少毫秒。
        ms: u64,
    },
    /// 一轮开始了、结束了（施工 LV-9：字幕用）。结束是写好的都念完了、作废了才算。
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
    /// 开始播了的那一句因为有人出声停下了（施工 LV-47）：那段人声里没有字的，之后同一句会从头再播（再记一次
    /// [`Entry::Saying`]）；说了话的，剩下的作废，不再播。
    Held {
        /// 哪一轮。
        round: u64,
        /// 哪一句。
        id: u64,
    },
    /// 听到的（或者主人打的）一句是让它停的说法（施工 LV-47）：照「让它停」处理，不为它开一轮。
    HushHeard {
        /// 这一行的编号。
        line: u64,
    },
    /// 认字说不清楚，或者没有字：不记台本。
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
    /// 这一句去掉括号里的旁白以后没有要念的字了（施工 LV-21）：不合成、不念、不上字幕。不记它的字。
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
    /// 嘴播一句出错了，或者一直不报念完：当念完了。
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
    /// 正常结束了。
    Ended,
    /// 没有好好结束：被打断、作废、出错。
    Interrupted,
    /// 正常结束了，一句要念的都没写（它选择不说）。
    Silent,
}

/// 哪里满了。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lost {
    /// 等认字的片段（心脏里，最多 [`crate::EngineConfig::pieces_max`] 段）。
    Piece,
    /// 「说」的流水线上的句子、合成好了等着念的句子。
    Sentence,
    /// 运行时：进来的声音。
    Audio,
    /// 运行时：交给心脏的字。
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
    /// 嘴的事件：不是正在播的那一次（停下了的）。
    Mouth,
    /// 声音已经有了的一句（施工 LV-12）：那一轮已经被打断、结束了，或者不是正在说的那一轮。不播。
    Voice,
}
