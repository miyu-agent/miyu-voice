//! 场控收的事件、交出的动作、记的每一笔。

mod note;

use crate::To;

pub use note::{Note, Odd, Row, What, Why};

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
    /// 文字参与者来了一条：记下最近一条文字的时刻，先等着，场上空了才交 [`Action::Invite`] 请宿主写（施工 LV-70，原来一到就
    /// 写），请了的成为它那一类（付费、文字）队里的一个单位（施工 LV-36），状态是「还没好」。主人的（[`Kind::Owner`]）不
    /// 等，当场就是一个单位，宿主一到就写。同一个编号已经在的只记一笔。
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
    /// 人的控制：「对它说」开或者关。打开时 AI 正在说的停下，留着的轮（[`Action::Park`]）一律作废（施工 LV-69）。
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
    /// 回答的后端：[`Action::Merge`] 的那一句怎么接的（施工 LV-83，`revise.rs`）。照交出去的先后，一句一个。
    Took {
        /// 哪一轮。
        round: u64,
        /// 怎么接的。
        how: Took,
    },
    /// 回答的后端：人的话并进了还没出声的一轮以后（[`Action::Merge`]），听过它又写了新的，或者不会再写了（施工 LV-83，
    /// `revise.rs`）。
    Revise {
        /// 哪一轮。
        round: u64,
        /// 真：以前写的照常播。假：不要了，播以后交来的。
        keep: bool,
    },
    /// 自己开口的两种轮（不确定是对谁说的话、安静了很久）开还是关（施工 LV-55）：关着时这两种都不开始，等着的照旧留着、打开以后
    /// 照常算。起来时开着。语音助手「叫唤醒词才听」时关掉：人只在叫醒它以后说话，它不该自己开口。
    Proactive {
        /// 开还是关。
        on: bool,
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
    /// [`Event::Follow`] 建；主人自己在文字参与者那一头打的字（施工 LV-70，[`Event::Written`]）也是它。排在所有文字单位和补谢
    /// 前面，这一轮照「回应说话的人」。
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

/// 正有一轮在跑时人对 AI 说的一句，后端怎么接的（施工 LV-83）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Took {
    /// 并进这一轮了。
    In,
    /// 这一轮重来：以前写的不要，另开一轮，连同以前的几句一起回。这一轮已经出声的照 [`Took::Later`]。
    Restart,
    /// 并不进去：这一轮播完再为它开一轮。
    Later,
}

/// 场控交出的动作。
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// 开始一轮。
    Start(Start),
    /// 正有一轮在跑时有人对 AI 说话：交给这一轮的后端，由它说怎么接（[`Event::Took`]，施工 LV-83）。
    Merge {
        /// 哪一轮。
        round: u64,
        /// 那一行的编号。
        line: String,
        /// 这一轮还没有出声：以前写的扣着。假的只能并进去或者排在后面。
        quiet: bool,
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
    /// 停下正在播的这一句，但它不作废（施工 LV-47）：被人声打断、这一轮留着，这一句之后从头再播，声音留着。施工 LV-62 起
    /// 能留着的轮正在播一句时人一开口就交它；人声是短的一声的，这一轮不留着，过一会儿这一句从头重播。
    Hold {
        /// 哪一句。
        id: u64,
    },
    /// 这一轮被人声打断，留着（施工 LV-47）：不打断，排着的句子留着，后端写出来的照旧收；之后 [`Action::Resume`] 接着说，
    /// 或者被「让它停」、换场景、收住、打开「对它说」时交 [`Action::Interrupt`] 作废。
    Park {
        /// 哪一轮。
        round: u64,
    },
    /// 留着的这一轮接着说（施工 LV-47）：回到正在跑的一轮。
    Resume {
        /// 哪一轮。
        round: u64,
    },
    /// 这一轮一句都没出声、不要了（施工 LV-83：人又说了一句，重来）：紧接着的「打断这一轮」不是人打断的。
    Drop {
        /// 哪一轮。
        round: u64,
    },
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
    /// 场上空了，请宿主写这几条的回答（施工 LV-70）：合成一个单位，编号是头一条的；宿主写出话来照这个编号报好
    /// （[`Event::Ready`]），写不出来的撤掉（[`Event::Withdraw`]）。付费的、点名的一次一条，普通的一次可以有几条。
    Invite {
        /// 这几条的编号，照交来的先后。
        ids: Vec<String>,
    },
    /// 收回一个请了的普通的单位（施工 LV-70）：还没播出第一句，有人说话了。宿主停下在写的、扔掉写好的；这几条回到等着的，下一次
    /// 再请（或者紧接着交 [`Action::Late`]）。
    Recall {
        /// 单位的编号（[`Action::Invite`] 的头一条）。
        id: String,
        /// 已经为它开了轮（还没播）的是哪一轮：紧接着是这一轮的 [`Action::Interrupt`]。
        round: Option<u64>,
    },
    /// 这几条普通的文字不回了（施工 LV-70）：等得太久、等着的太多，或者收回的次数到了。
    Late {
        /// 这几条的编号。
        ids: Vec<String>,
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
    /// 被打断以后再开的（[`Reason::CutOff`]，施工 LV-76）：被打断、作废了的是哪一轮；别的是 `None`。
    pub cut: Option<u64>,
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
    /// 说到一半被人打断、那个人说了话，不是对 AI 说的（施工 LV-76）：旧的一轮作废了，听过以后再决定接着说什么。
    CutOff,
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
    /// 队里还有几个单位在等（两类加起来，好没好都算，施工 LV-36），加上等着请宿主写的几条（施工 LV-70）。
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
