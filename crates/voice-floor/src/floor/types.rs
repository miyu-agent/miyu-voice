//! 场控收的事件、交出的动作、记的每一笔。

use crate::To;

/// 交给 [`crate::Floor::handle`] 的事件。事件到的时间由 `handle` 的参数交进来；听的四种另带人声真实的时刻 `at`（毫秒，
/// 和 `handle` 的时间同一个钟，扣掉了检测的滞后，施工 LV-6），比 `handle` 的时间还晚的当成那个时间。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// 听：有人开口了。
    Onset {
        /// 人声真实开口的时刻。
        at: u64,
    },
    /// 听：人声停了一下（这个人声区间还没有结束）。
    Pause {
        /// 人声真正停下的时刻。
        at: u64,
    },
    /// 听：停了一下以后又接着说了。
    Resume {
        /// 人声真正接上的时刻。
        at: u64,
    },
    /// 听：人声结束了。
    Quiet {
        /// 人声真实结束的时刻。
        at: u64,
    },
    /// 听：一句话判断完了（LV-2 的「对谁说」）。
    Judged(Judged),
    /// 文字参与者来了一条（施工 LV-36）：建一个单位，排在它那一类（付费、文字）的队尾，状态是「还没好」；记下最近一条文字的
    /// 时刻。同一个编号已经在队里的只记一笔。
    Written(Written),
    /// 宿主建一个不对应新文字的单位（「后续」，施工 LV-36）：排在它那一类的队尾，状态是「还没好」。不改最近一条文字的时刻；
    /// 付费单位的后续不查致谢（`kind` 里的词不看）。
    Follow {
        /// 单位的编号（同一时刻在队里的不重）。
        id: String,
        /// 种类：决定排进哪一类、开轮时的原因。
        kind: Kind,
    },
    /// 宿主报这个单位有话可播了（施工 LV-36）。不在队里的只记一笔。
    Ready {
        /// 单位的编号。
        id: String,
    },
    /// 宿主撤掉一个还没开轮的单位（施工 LV-36）：从队里拿掉。不在队里的（不认识的、已经开了轮的）只记一笔。
    Withdraw {
        /// 单位的编号。
        id: String,
    },
    /// 主动还是保守（调用者按 LV-2 的「最近 5 分钟有没有第二个人声」交进来）。
    Mode(Mode),
    /// 回答的后端：这一轮开始了。
    RoundStarted {
        /// 哪一轮（[`Action::Start`] 给的编号）。
        round: u64,
    },
    /// 回答的后端：出了一句要说的话。
    Sentence(Sentence),
    /// 回答的后端：开始用工具。
    ToolStarted {
        /// 哪一轮。
        round: u64,
    },
    /// 回答的后端：工具回来了。
    ToolReturned {
        /// 哪一轮。
        round: u64,
    },
    /// 回答的后端：这一轮结束了。宿主让一个已经开了轮的单位先收尾（让出场，施工 LV-36）时也发它：排着的句子播完就收尾，
    /// 之后再来的这一轮的句子交「没说出来」。
    RoundEnded {
        /// 哪一轮。
        round: u64,
    },
    /// 播放：一句开始播了。
    PlayStarted {
        /// 哪一句。
        id: u64,
    },
    /// 播放：一句播完了。
    PlayEnded {
        /// 哪一句。
        id: u64,
    },
    /// 播放：一句被停下了。
    PlayStopped {
        /// 哪一句。
        id: u64,
        /// 这一句播了多少毫秒。
        played: u64,
    },
    /// 人的控制：「对它说」开或者关。
    Address {
        /// 开着没有。
        on: bool,
    },
    /// 人的控制：「让它停」。另外清掉队里排着的单位和欠的补谢（施工 LV-36）。
    Hush,
    /// 换了会话（施工 LV-11）：正在播的停、正在跑的一轮打断、排着的丢掉（同「让它停」），但不设「让它停」之后的那段
    /// 不开始第 4、5、6 种的时间；和会话有关的东西（等着回的行、欠的致谢、上一轮怎么结束的、聊得正热、各种冷却）都忘掉，
    /// 「安静了很久」从这一刻重新数。房间里实际发生的事（人声、AI 的声音什么时候停的、主动还是保守）照旧。
    Switch {
        /// 换过去的会话里普通的文字要离 AI 上次说完多久（毫秒，施工 LV-17）；`None` 用配置里的
        /// [`crate::FloorConfig::plain_after`]。和换会话同一时刻生效，到下一次换会话为止。
        plain_after: Option<u64>,
        /// 换过去的会话里一轮最多说多久（毫秒，施工 LV-23、LV-25）：一句播完时这一轮播出去的声音加起来不短于它，或者已经完整
        /// 播过一句、下一句播了会超过它，这一轮到此为止（[`Action::Capped`]）；头一句不管多长都播。`None` 或者 0 没有这道闸。
        /// 和换会话同一时刻生效，到下一次换会话为止。
        speak_max: Option<u64>,
    },
    /// 回答的后端：这一轮（或者并进它的几行）是主人直接对 AI 说的（施工 LV-23）：不受一轮最多说多久的闸管。不属于正在跑的
    /// 那一轮的只记一笔。
    Direct {
        /// 哪一轮。
        round: u64,
    },
    /// 回答的后端：这一轮要收住（施工 LV-19：一轮光调工具、一直不说话）。走打断的那条路（正在播的停、交出「打断这一轮」），
    /// 但不算「它选择不说」（不翻倍），不设「让它停」之后的那段时间，这一轮欠的致谢不补。不属于正在跑的那一轮的只记一笔。
    Cancel {
        /// 哪一轮。
        round: u64,
    },
    /// 钟：到点了（[`crate::Floor::deadline`] 说的时刻）。
    Tick,
}

/// 一句话判断完了。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged {
    /// 谁说的。
    pub speaker: String,
    /// 对谁说的。
    pub to: To,
    /// 这一行的编号。
    pub line: String,
    /// 这句话结束的时间（毫秒）。
    pub end: u64,
}

/// 文字参与者来了一条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// 这一条的编号。
    pub id: String,
    /// 是谁。
    pub from: String,
    /// 文字。
    pub text: String,
    /// 种类。
    pub kind: Kind,
}

/// 文字的种类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// 普通的。
    Plain,
    /// 点名叫 AI 的。
    Named,
    /// 付费的：带着致谢里必须说到的词（例如发的人的名字）。
    Paid {
        /// 致谢里必须说到的词。
        words: Vec<String>,
    },
    /// 主人的（施工 LV-43）：主线上不是宿主开的轮（主人在网页里打字、斜杠命令）写出来的话、主人说的轮的后续，宿主用
    /// [`Event::Follow`] 建。排在所有文字单位和补谢前面，这一轮照「回应说话的人」。
    Owner,
}

/// 回答的后端出的一句要说的话。场控只知道它的编号、文字和声音的时长，不知道声音是怎么产生的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sentence {
    /// 哪一轮。
    pub round: u64,
    /// 这一句的编号。
    pub id: u64,
    /// 文字（致谢检查用）。
    pub text: String,
    /// 声音的时长（毫秒）。
    pub duration: u64,
}

/// 主动还是保守。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// 主动：最近没有第二个人声（一对一）。
    #[default]
    Active,
    /// 保守：最近有第二个人声。
    Cautious,
}

/// 场控交出的动作。
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// 开始一轮。
    Start(Start),
    /// 正有一轮在跑时有人对 AI 说话：并进这一轮，不另开。
    Merge {
        /// 哪一轮。
        round: u64,
        /// 并进去的那一行的编号。
        line: String,
    },
    /// 播这一句。
    Play {
        /// 哪一句。
        id: u64,
    },
    /// 压低音量。
    Duck,
    /// 恢复音量。
    Unduck,
    /// 停下：正在播的停掉（排着的句子在场控里，一起丢掉）。
    Stop,
    /// 打断这一轮。
    Interrupt {
        /// 哪一轮。
        round: u64,
        /// 听到了哪里。
        reached: Reached,
    },
    /// 这几句没说出来：准备好但是过期了的句子，或者不属于正在跑的那一轮的句子。
    Unsaid {
        /// 句子的编号。
        ids: Vec<u64>,
    },
    /// 让听的那一头就地结束这一句（「对它说」在人说话中途被关掉）。
    EndUtterance,
    /// 这一轮说到了一轮最多说多久（施工 LV-23）：紧接着是这一轮的 [`Action::Interrupt`]（这时没有在播的句子）。
    Capped {
        /// 哪一轮。
        round: u64,
        /// 落闸时这一轮已经播出去的声音加起来多少毫秒（因为下一句会说超而落闸的，可能小于 `speak_max`，施工 LV-25）。
        spoken: u64,
    },
    /// 记一笔。
    Log(Note),
}

/// 开始一轮。
#[derive(Debug, Clone, PartialEq)]
pub struct Start {
    /// 这一轮的编号，从 1 起。后端的事件用它说是哪一轮。
    pub round: u64,
    /// 为什么开始。
    pub reason: Reason,
    /// 回的是哪几行（说的话的编号、文字的编号）。
    pub lines: Vec<String>,
    /// 当前情况。
    pub situation: Situation,
}

/// 为什么开始一轮（施工单第三节的六种，加上「补上名字」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// 第 1 种：有人用语音对 AI 说话。
    Addressed,
    /// 第 2 种：付费的文字。
    Paid,
    /// 第 3 种：点名叫 AI 的文字。
    Named,
    /// 第 4 种：普通的文字。
    Plain,
    /// 第 5 种：不确定是对谁说的语音。
    Unsure,
    /// 第 6 种：安静了很久。
    Silence,
    /// 致谢没有说到付费的文字带的词：补上名字。
    Thanks,
    /// 主人的单位（[`Kind::Owner`]，施工 LV-43）。
    Owner,
}

/// 当前情况：结构化的，不是文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Situation {
    /// 主动还是保守。
    pub mode: Mode,
    /// 是不是聊得正热。
    pub hot: bool,
    /// 上一轮怎么结束的。
    pub previous: Previous,
    /// 离 AI 上次说完多少毫秒；还没说过是 `None`。
    pub since_ai: Option<u64>,
    /// 离人声上次结束多少毫秒；还没有过是 `None`。
    pub since_voice: Option<u64>,
    /// 安静了多久（毫秒，施工 LV-11）：离「人声上次结束、AI 的声音上次结束、上一条文字进来、场控收到头一个事件（起来）、
    /// 换会话」里最晚的那个多久。有人正在说、AI 正在播时是 0。「安静了很久」那一轮说的秒数照它。
    pub quiet: u64,
    /// 队里还有几个单位在等（两类加起来，好没好都算，施工 LV-36）。
    pub waiting: usize,
}

/// 上一轮怎么结束的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Previous {
    /// 还没有过。
    Nothing,
    /// 说了话，正常结束。
    Spoke,
    /// 一句话都没有出（它选择不说）。
    Silent,
    /// 出了句子，可是一句都没有播（都过期了）。
    Unsaid,
    /// 被人声打断，或者「对它说」打开时被停下。
    Interrupted,
    /// 「让它停」。
    Hushed,
    /// 太久没有事件，当作结束。
    TimedOut,
    /// 后端一直不说话，被收住了（[`Event::Cancel`]，施工 LV-19）。
    Cancelled,
    /// 说到了一轮最多说多久，被收住了（[`Action::Capped`]，施工 LV-23）。
    Capped,
}

/// 听到了哪里。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reached {
    /// 完整播完的句子的编号（剩下不到 500 毫秒、让它播完的那一句也算在里面）。
    pub done: Vec<u64>,
    /// 被停的那一句和它播了多少毫秒（按「播这一句」或者「开始播了」到停下的时间算）。
    pub cut: Option<(u64, u64)>,
}

/// 五个状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    /// 没人说。
    Quiet,
    /// 人在说。
    Human,
    /// AI 在准备：一轮开始了，第一句还没播。
    Preparing,
    /// AI 在说。
    Speaking,
    /// AI 在做事：用工具，话语权放开。
    Working,
}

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
    /// 一轮结束了。
    Finish(u64),
    /// 这一种开始的最短间隔翻倍了：现在是多少毫秒。
    Double(Reason, u64),
    /// 记下要补上名字。
    Owe(usize),
    /// 一轮刚结束，有人对 AI 说的话等这一轮播完再开始。
    Defer,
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
    /// 有人开口了。
    Onset,
    /// 这一次人声区间里攒够了 `cut_after`（默认 800 毫秒）的人声。
    Persisted,
    /// 人声结束了。
    VoiceEnded,
    /// 「让它停」。
    Hush,
    /// 换了会话（施工 LV-11）：切换时的停下、打断，以及切换以后才到的、属于旧的一轮的事件。
    Switch,
    /// 这一轮被收住了（[`Event::Cancel`]，施工 LV-19）。
    Cancel,
    /// 这一轮说到了一轮最多说多久（[`Action::Capped`]，施工 LV-23）。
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
