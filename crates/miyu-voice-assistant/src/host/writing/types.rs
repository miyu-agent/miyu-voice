//! 在写的回答进出的类型（施工 LV-37）：配置、交进来的事、要做的事。

use serde_json::Value;
use voice_engine::{Clip, Heard, Thought};
use voice_floor::Reason;

/// 各处的数（施工单「配置」那张表）。默认值是开工时定的，测试里可以改。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Limits {
    /// 没播完的文字单位到这么多，不付费的文字回 `busy`：3（施工 LV-47 从 8 改的：真模型回放里 8 太松，排着的要等半分钟以上）。
    pub busy: usize,
    /// 「让它停」以后多久里不付费的文字回 `busy`：30 秒。
    pub hush_ms: u64,
    /// 还没让出场、不是主人直接说的活，多久没有核心的事件就收住：60 秒。
    pub idle_ms: u64,
    /// 让出场以后、不是主人直接说的活，最多再调几批工具：24（施工 LV-60 从 40 改成 12：只有一条主线，它占着就挡着所有人；
    /// 2026-12-18 项目主人改成 24，和下面的 120 秒一起；没有量过）。
    pub steps_after_yield: u32,
    /// 让出场以后、不是主人直接说的活，最多再跑多久：120 秒（施工 LV-60 从 180 秒改成 60 秒；2026-12-18 项目主人改成 120 秒：
    /// 60 秒不够干活，120 秒是 agent 常用的数；没有量过）。
    pub time_after_yield_ms: u64,
    /// 主线缓存最多记多少条旁听：512。
    pub heard_max: usize,
    /// 开轮失败最多重试几次：3。
    pub retries: u32,
    /// 普通的文字交来（收回来）以后多久场控都没有来请、也没有说不回了，就当成事情在路上丢了、不回了：90 秒（施工 LV-70；场
    /// 控自己 60 秒就会说不回了，这一道平常用不到。没有量过）。
    pub lost_ms: u64,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            busy: 3,
            hush_ms: 30_000,
            idle_ms: 60_000,
            steps_after_yield: 24,
            time_after_yield_ms: 120_000,
            heard_max: 512,
            retries: 3,
            lost_ms: 90_000,
        }
    }
}

/// 场控里的一类（报好、建后续用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// 付费的。
    Paid,
    /// 点名的。
    Named,
    /// 普通的。
    Plain,
    /// 主人的（主人说的轮、外来的轮的后续；施工 LV-70：主人自己在文字参与者那一头打的字）。
    Owner,
}

/// 交来的一条文字（`conversation.write`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Text {
    /// 在主线里的序号。
    pub seq: u64,
    /// 种类（付费、点名、普通；主人自己打的是「主人」，一到就写、算主人直接说的，施工 LV-70）。
    pub class: Class,
    /// 记进会话时的 `venue.msg`（可以没有，那时照主线缓存）。
    pub msg: Option<String>,
}

/// 场控开的一轮怎么到头的（引擎报的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Over {
    /// 正常结束（含它选择不说）。
    Ended,
    /// 被打断：听到了哪里。
    Interrupted {
        /// 听到了哪里。
        heard: Heard,
    },
    /// 被收住（说够了、光调工具）。
    Cancelled,
}

/// 交进来的事。
#[derive(Debug, Clone, PartialEq)]
pub enum In {
    /// 主线换了（起来、开场景、关场景）：以前的活全部收掉，`main` 是新的主线（没开成的是 `None`）。
    Switch {
        /// 新的主线。
        main: Option<String>,
    },
    /// 场控开了一轮（引擎叫头脑 `start`）：`seqs`、`direct` 是调用者照行号对出来的主线序号和「主人直接说的」。
    Start {
        /// 场控的轮。
        round: u64,
        /// 原因。
        reason: Reason,
        /// 回的行（文字单位的轮是那一段的编号）。
        lines: Vec<String>,
        /// 回的行在主线里的序号。
        seqs: Vec<u64>,
        /// 是不是主人直接对它说的。
        direct: bool,
    },
    /// 场控说并进（主人的话并进正在跑的那一轮）。
    Merge {
        /// 场控的轮。
        round: u64,
        /// 并进的行在主线里的序号。
        seqs: Vec<u64>,
        /// 是不是主人直接对它说的。
        direct: bool,
        /// 那一轮还没有出声：可以重来（施工 LV-83）。
        quiet: bool,
    },
    /// 场控请写这几条文字的回答（施工 LV-70）：合成一件活，单位的编号是头一条的。
    Invite {
        /// 这几条的行号。
        ids: Vec<String>,
    },
    /// 场控收回请了的一个单位（施工 LV-70）：还没播出第一句，有人说话了。
    Recall {
        /// 单位的编号。
        id: String,
    },
    /// 场控说这几条不回了（施工 LV-70）。
    Late {
        /// 这几条的行号。
        ids: Vec<String>,
    },
    /// 核心推来的一条事件（`event` 推送的 `session`、`event`）。
    Event {
        /// 哪个会话。
        session: String,
        /// 事件。
        event: Value,
    },
    /// 画面要回来了（[`Do::Look`]，施工 LV-79）：没有新的、拿不到的是 `None`。
    Looked {
        /// 哪件活。
        job: u64,
        /// 那张画面记进主线的序号。
        look: Option<u64>,
    },
    /// 开轮（[`Do::Respond`]）的结果：成了的带回应的 `events`（认只带事实的那一轮用，施工 LV-43）。
    Responded {
        /// 哪件活。
        job: u64,
        /// 成了没有。
        ok: bool,
        /// 回应的 `events`。
        events: Vec<u64>,
    },
    /// 朗读工具的语音取回来了（[`Do::Fetch`]）。
    Voice {
        /// 哪件活。
        job: u64,
        /// 那次调用的字。
        text: String,
        /// 声音。
        clip: Clip,
    },
    /// 引擎报场控开的一轮到头了。
    Over {
        /// 场控的轮。
        round: u64,
        /// 怎么到头的。
        how: Over,
    },
    /// 引擎报这一轮这几句没说出来。
    Unsaid {
        /// 场控的轮。
        round: u64,
        /// 这几句。
        texts: Vec<String>,
    },
    /// 「让它停」。
    Hush,
    /// 钟（调用者每秒左右交一次）。
    Tick,
}

/// 开轮时这一轮是为什么开的（调用者照它写 `tail`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// 一条文字。
    Text(Class),
    /// 场控开的轮。
    Floor(Reason),
}

/// 要记进主线的事实（调用者照 `words.rs` 拼字；主线空着时才交出来）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// 主线上的回答被打断了，听到了哪里。
    Interrupted(Heard),
    /// 主线上写好了、没说出来的。
    Unsaid(Vec<String>),
}

/// 撤掉的原因（推给直播包的 `dropped`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// 它选择不说。
    Silent,
    /// 开不了这一轮。
    Failed,
    /// 让出场以后调工具太多批。
    Runaway,
    /// 太久没动静、让出场以后跑太久。
    Timeout,
    /// 让出场以后占着主线，主人说的轮来了：打断了它（施工 LV-60）。
    Preempted,
    /// 让它停了。
    Stopped,
    /// 换了场景。
    Switched,
    /// 普通的文字等得太久、等着的太多，或者写了几次都被人说话打断（施工 LV-70）。
    Late,
}

/// 收不下这条文字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// 没播完的太多，或者在「让它停」以后的那段时间里（不付费的）。
    Busy,
}

/// 要做的事。
#[derive(Debug, Clone, PartialEq)]
pub enum Do {
    /// 要开轮了，先要一张现在的画面（施工 LV-79，场景带了 `look` 才有）：做完交回 [`In::Looked`]，再开轮。
    Look {
        /// 哪件活。
        job: u64,
        /// 哪个会话。
        session: String,
        /// 这一轮回的序号（只带事实开的是空的）。
        to: Vec<u64>,
    },
    /// `session.respond {session, to, facts?, tail?, direct?}`：`msgs` 是「只回这几条」要填的平台编号；`join` 是并进正在跑的
    /// 一轮。做完交回 [`In::Responded`]（并进的不用交）。
    Respond {
        /// 哪件活。
        job: u64,
        /// 哪个会话。
        session: String,
        /// 回的序号（那个会话里的）。收回以前写过的几条不在里面（施工 LV-70：当过触发的核心不让再放进 `to`，回
        /// `already_answered`），只写在 `msgs` 里；一条都没剩就是空的，照事实开。
        to: Vec<u64>,
        /// 开轮以前要来的那张画面的序号（施工 LV-79），也放进 `to`。它不是回的谁：`msgs`、字幕的 `seqs` 都没有它。
        look: Option<u64>,
        /// 平台编号：这一轮回的每一条都在，含不在 `to` 里的。
        msgs: Vec<String>,
        /// 回的文字里最早那一条的序号（不在 `to` 里的也算）；不是文字的是 `None`。
        first: Option<u64>,
        /// 为什么开。
        ask: Ask,
        /// 场控开的轮的编号（调用者照它找回这一轮的当前情况）；文字的活没有。
        round: Option<u64>,
        /// 主人直接说的。
        direct: bool,
        /// 并进。
        join: bool,
    },
    /// `session.interrupt {session, queued: "keep"}`。
    Interrupt {
        /// 哪个会话。
        session: String,
    },
    /// 往主线记一块事实（`session.note`）。
    Note(Fact),
    /// 交引擎：这个单位好了（`Handle::ready`）。
    Ready {
        /// 单位的编号。
        id: String,
    },
    /// 交引擎：撤掉这个单位（`Handle::withdraw`）。
    Withdraw {
        /// 单位的编号。
        id: String,
    },
    /// 交引擎：建一个后续（`Handle::follow`）。
    Follow {
        /// 单位的编号。
        id: String,
        /// 哪一类。
        class: Class,
    },
    /// 交引擎一个头脑的事件（轮是场控的轮）。
    Think(Thought),
    /// 交引擎朗读工具的语音（`Handle::voice`）。
    Voice {
        /// 场控的轮。
        round: u64,
        /// 字。
        text: String,
        /// 声音。
        clip: Clip,
    },
    /// 取回朗读工具的语音（blob），交回 [`In::Voice`]。
    Fetch {
        /// 哪件活。
        job: u64,
        /// 哪个会话。
        session: String,
        /// blob。
        blob: String,
        /// 那次调用的字。
        text: String,
    },
    /// 主线被清空或者压缩了（施工 LV-51、LV-53：`context.compacted`，不管 `trigger` 是什么）：调核心的那一头重新记语音的说明和
    /// 人名，推一条字幕事件 `cleared`（带 `why`）告诉打开场景的那个包。
    Cleared {
        /// 哪个会话。
        session: String,
        /// `context.compacted` 的 `trigger` 原样（`clear`、`manual`、`auto`……）。
        why: String,
    },
    /// 推字幕：这一条没回成、不会再回。
    Dropped {
        /// 文字的序号。
        seq: u64,
        /// 为什么。
        why: Why,
    },
}
