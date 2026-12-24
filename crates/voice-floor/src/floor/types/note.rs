//! 场控记的每一笔：做了什么、为什么、等了多久（施工 LV-47 从 `types.rs` 拆出来）。

use super::Reason;

/// 记一笔：做了什么、为什么、等了多久。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Note {
    /// 做了什么。
    pub what: What,
    /// 为什么。
    pub why: Why,
    /// 等了多久（毫秒）：播一句是离「上一个声音结束」多久，开始一轮是这件事从来了到开始等了多久，人声引起的停下、打断是
    /// 这一次人声区间里攒了多少毫秒的人声，恢复音量是人声从开口到结束多久，其余是 0。
    pub waited: u64,
}

/// 做了什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// 开始了一轮。
    Start(u64),
    /// 并进了一轮。
    Merge(u64),
    /// 播了一句。
    Play(u64),
    /// 压低音量。
    Duck,
    /// 恢复音量。
    Unduck,
    /// 停下。
    Stop,
    /// 打断了一轮。
    Interrupt(u64),
    /// 交出了「没说出来」：几句。
    Unsaid(usize),
    /// 让听的那一头就地结束这一句。
    EndUtterance,
    /// 让正在播的这一句播完（剩下不到 500 毫秒）。
    LetFinish(u64),
    /// 停下正在播的这一句、留着以后从头再播（施工 LV-47）。
    Hold(u64),
    /// 这一轮被人声打断，留着（施工 LV-47）。
    Park(u64),
    /// 留着的这一轮接着说（施工 LV-47）。
    Resume(u64),
    /// 一轮结束了。
    Finish(u64),
    /// 这一种开始的最短间隔翻倍了：现在是多少毫秒。
    Double(Reason, u64),
    /// 记下要补上名字。
    Owe(usize),
    /// 一轮刚结束，有人对 AI 说的话等这一轮播完再开始。
    Defer,
    /// 请宿主写几条文字的回答（施工 LV-70）。
    Invite(usize),
    /// 收回了几条请了的普通的文字（施工 LV-70）。
    Recall(usize),
    /// 几条普通的文字不回了（施工 LV-70）。
    Late(usize),
    /// 被打断、作废了的这一轮：要再开一轮（施工 LV-76，[`Why::Heard`]），或者不开了（[`Why::Late`]）。
    CutOff(u64),
    /// 不合常理的事件：没理它，或者照说得通的样子收拾了。
    Ignore,
}

/// 为什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// 开始一轮的原因。
    Rule(Reason),
    /// 正有一轮在跑。
    Running,
    /// 播：按间隔表的哪一行。
    Row(Row),
    /// 有人开口了：压低音量，或者（施工 LV-62）停下正在播的这一句、留着从头再播（[`What::Hold`]）。
    Onset,
    /// 这一次人声区间里攒够了 `cut_after`（默认 800 毫秒）的人声。
    Persisted,
    /// 人声结束了。
    VoiceEnded,
    /// 「让它停」。
    Hush,
    /// 换了会话（施工 LV-11）：切换时的停下、打断，以及切换以后才到的、属于旧的一轮的事件。
    Switch,
    /// 这一轮被收住了（[`crate::Event::Cancel`]，施工 LV-19）。
    Cancel,
    /// 这一轮说到了一轮最多说多久（[`crate::Action::Capped`]，施工 LV-23）。
    Capped,
    /// 「对它说」打开时 AI 正在说。
    AddressOn,
    /// 「对它说」在人说话中途被关掉。
    AddressOff,
    /// 等不到空档，超过 8 秒。
    Expired,
    /// AI 在准备时人声持续超过 8 秒。
    LongVoice,
    /// 一轮正常结束。
    Done,
    /// 第 4、5、6 种开始的一轮一句话都没有出。
    Silent,
    /// 致谢没有说到必须说到的词。
    Missing,
    /// 请了的普通的单位开了轮、还没播，有人说话了，收回（施工 LV-70）。
    Recalled,
    /// 打断它的人说了话（施工 LV-76）：留着的一轮作废，不原样接着说。
    Heard,
    /// 等得太久、收回的次数到了（施工 LV-70）：普通的文字不回了；留着的普通的、点名的一轮作废。被打断以后要开的一轮等得太
    /// 久、连着开得太多：不开了（施工 LV-76）。
    Late,
    /// 听过后来并进来的那一句又写了新的（施工 LV-83）：以前写的不要了。
    Revised,
    /// 不合常理。
    Odd(Odd),
}

/// 间隔表的哪一行。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// 回应刚对它说完话的人：200 到 600 毫秒，从人声结束算。被打断以后也走这一行。
    Reply,
    /// 同一轮里句和句之间：0。
    SameRound,
    /// 另一轮的第一句：1000 到 2500 毫秒，从上一个声音结束算。
    NextRound,
    /// 上一轮连续说了 15 秒以上：2000 到 4000 毫秒。
    AfterLong,
    /// 之前没有任何声音：立刻。
    Fresh,
}

/// 不合常理的事件。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Odd {
    /// 时间往回走了：按上一次的时间算。
    ClockBack,
    /// 已经有人在说，又来了一个开口。
    DoubleOnset,
    /// 没有开口就来了人声结束。
    QuietWithoutOnset,
    /// 没有开口就来了停顿。
    PauseWithoutOnset,
    /// 没有开口就来了接着说。
    ResumeWithoutOnset,
    /// 已经停着，又来了一个停顿。
    DoublePause,
    /// 没有停着就来了接着说。
    ResumeWithoutPause,
    /// 不属于正在跑的那一轮（已经结束的、没开始过的）。
    NotThisRound,
    /// 同一轮里同一个编号的句子来了两次。
    Duplicate,
    /// 一轮里排着的句子满了。
    QueueFull,
    /// 等着的文字、单位满了，丢掉最早的一条。
    TooMany,
    /// 建单位时这个编号已经在队里了（施工 LV-36）。
    SameUnit,
    /// 报好、撤掉的单位不在队里（不认识的、已经开了轮的，施工 LV-36）。
    NoUnit,
    /// 播放报的不是正在播的那一句（没播过的、已经播完的）。
    NotPlaying,
    /// 同一句播完了两次。
    TwiceEnded,
    /// 没有开始用工具就来了工具回来。
    NoTool,
    /// 一轮已经结束过了，又来了一次结束。
    AlreadyEnded,
    /// 一轮太久没有任何事件，当作结束。
    RoundTimeout,
    /// 播放一直不报播完，当作播完。
    PlayTimeout,
}
