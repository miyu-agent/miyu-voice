//! 进出心脏的东西：消息、片段、认出来的字、台本的一行、听到了哪里、一段声音、头脑和嘴报的事件、人的控制。

use std::fmt;

use voice_floor::{Kind, To, Written};
use voice_hear::{Confidence, RATE, Who};

/// 认不出是谁的说话人写成这个记号。登记的人用名字，自动归出来的人用 `#编号`。
pub const UNKNOWN: &str = "?";

/// 「念得出来」的转换：一句文字 → 念的文字；没有可念的交回 `None`（这一句不合成）。由调用者交进来。
pub type Speakable = Box<dyn Fn(&str) -> Option<String> + Send>;

/// 一个单人片段（时间换成了毫秒）。打印时声音只写有多少个采样。
#[derive(Clone, PartialEq)]
pub struct Piece {
    /// 开始的时间（毫秒）。
    pub start: u64,
    /// 结束的时间（毫秒）。
    pub end: u64,
    /// 这一段的声音（16 kHz 单声道）。
    pub audio: Vec<f32>,
    /// 说话人；认不出的是 `None`。
    pub speaker: Option<Who>,
    /// 把握程度：只有「确定」算把握够。
    pub confidence: Confidence,
}

impl Piece {
    /// 从听的那一头的片段换过来：采样位置换成毫秒，`origin` 是采样位置 0 对应的毫秒数（和心脏的钟同一个起点）。
    #[must_use]
    pub fn from_hear(piece: voice_hear::Piece, origin: u64) -> Piece {
        Piece {
            start: origin.saturating_add(samples_to_ms(piece.start)),
            end: origin.saturating_add(samples_to_ms(piece.end)),
            audio: piece.audio,
            speaker: piece.speaker,
            confidence: piece.confidence,
        }
    }
}

/// 采样数换成毫秒（16 kHz）。
pub(crate) fn samples_to_ms(samples: u64) -> u64 {
    let rate = u64::try_from(RATE).unwrap_or(16_000).max(1);
    samples.saturating_mul(1000) / rate
}

impl fmt::Debug for Piece {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Piece")
            .field("start", &self.start)
            .field("end", &self.end)
            .field("audio", &format_args!("<{} samples>", self.audio.len()))
            .field("speaker", &self.speaker)
            .field("confidence", &self.confidence)
            .finish()
    }
}

/// 认出来的字。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transcript {
    /// 文字。
    pub text: String,
    /// 清不清楚：不清楚的不记台本、不交场控，只记一笔。
    pub clear: bool,
}

/// 台本的一行。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// 谁说的：登记的人用名字，自动归出来的人用 `#编号`，认不出的是 [`UNKNOWN`]。
    pub speaker: String,
    /// 开始的时间（毫秒）。
    pub start: u64,
    /// 结束的时间（毫秒）。
    pub end: u64,
    /// 说了什么。
    pub text: String,
    /// 对谁说的。
    pub to: To,
    /// 判成对 AI 说的，只因为 AI 刚说完他就说了话（[`voice_floor::Basis::Reply`]，施工 LV-84）：没有叫名字，也没有按键。
    pub reply: bool,
    /// 认人的把握程度（施工 LV-6）：「可能」的，头脑写说话人时可以标出来。
    pub confidence: Confidence,
}

/// 听到了哪里：打断一轮时交给头脑。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Heard {
    /// 完整播完的那几句的文字（照先后）。
    pub done: Vec<String>,
    /// 被停的那一句大约播到的地方：按播了的毫秒数占时长的比例，在这一句的文字里按字符取前面那一截；没有被停的、
    /// 一个字都没播到的是 `None`。
    pub cut: Option<String>,
}

/// 一段合成好的声音。打印时声音只写有多少个字节。
#[derive(Clone, PartialEq, Eq)]
pub struct Clip {
    /// 声音（嘴认得的格式，例如 wav）。
    pub audio: Vec<u8>,
    /// 时长（毫秒）。
    pub duration: u64,
}

impl fmt::Debug for Clip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Clip")
            .field("audio", &format_args!("<{} bytes>", self.audio.len()))
            .field("duration", &self.duration)
            .finish()
    }
}

/// [`crate::Mouth::play`] 怎么回来的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Played {
    /// 播完了。
    Finished,
    /// 被停了。
    Stopped,
    /// 出错了（例如没有音箱）。
    Failed(String),
}

/// 头脑往回报的事件。`round` 是 [`crate::Brain::start`] 给的轮的编号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Thought {
    /// 这一轮开始了。
    Started {
        /// 哪一轮。
        round: u64,
    },
    /// 出了一段字（一个字、半句、几句都可以）。
    Text {
        /// 哪一轮。
        round: u64,
        /// 字。
        text: String,
    },
    /// 一条回答写完了，这一轮后面可能还有（施工 LV-81）：半句先交出去，下一条从头切句，场景里又从它的头一段念起。
    Next {
        /// 哪一轮。
        round: u64,
    },
    /// 人对 AI 说的一句怎么接的（[`crate::Brain::merge`] 的回话，施工 LV-83）：照交来的先后，一句一个。
    Took {
        /// 哪一轮。
        round: u64,
        /// 怎么接的。
        how: voice_floor::Took,
    },
    /// 人的话并进了还没出声的这一轮以后（施工 LV-83）：听过它又写了新的，以前写的不要了（`keep` 是假，新写的跟着来）；或者
    /// 不会再写了，以前写的照常说（`keep` 是真）。那时已经出声的不管它。
    Revised {
        /// 哪一轮。
        round: u64,
        /// 以前写的还要不要。
        keep: bool,
    },
    /// 开始用工具。
    ToolStarted {
        /// 哪一轮。
        round: u64,
    },
    /// 工具回来了。
    ToolReturned {
        /// 哪一轮。
        round: u64,
    },
    /// 这一轮结束了。
    Ended {
        /// 哪一轮。
        round: u64,
    },
    /// 这一轮（或者并进它的几行）向核心担保了是主人直接对 AI 说的（`session.respond` 的 `direct`，施工 LV-12）：光调工具、
    /// 不说话也不收住它（施工 LV-19）。
    Direct {
        /// 哪一轮。
        round: u64,
    },
    /// 这一轮被人从外面打断了（施工 LV-51：人在界面里按了停，不是场控打断的）：正在播的停下、排着的丢掉、留着的作废，
    /// 告诉头脑的是「收住」（[`crate::Brain::cancel`]），不报听到了哪里。
    Stopped {
        /// 哪一轮。
        round: u64,
    },
}

impl Thought {
    /// 哪一轮。
    #[must_use]
    pub fn round(&self) -> u64 {
        match self {
            Thought::Started { round }
            | Thought::Text { round, .. }
            | Thought::ToolStarted { round }
            | Thought::ToolReturned { round }
            | Thought::Ended { round }
            | Thought::Direct { round }
            | Thought::Next { round }
            | Thought::Took { round, .. }
            | Thought::Revised { round, .. }
            | Thought::Stopped { round } => *round,
        }
    }
}

/// 嘴往回报的事件。`id` 是 [`crate::Job::Play`] 里那一句的编号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spoken {
    /// 开始播了。
    Started {
        /// 哪一句。
        id: u64,
    },
    /// 播完了。
    Ended {
        /// 哪一句。
        id: u64,
    },
    /// 被停了。
    Stopped {
        /// 哪一句。
        id: u64,
    },
    /// 出错了。
    Failed {
        /// 哪一句。
        id: u64,
        /// 说明。
        error: String,
    },
}

/// 人的控制。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// 「对它说」开或者关。
    Address(bool),
    /// 「让它停」。
    Hush,
    /// 自己开口的两种轮（不确定、安静了很久）开还是关（施工 LV-55，[`voice_floor::Event::Proactive`]）。
    Proactive(bool),
    /// 换了会话（施工 LV-11）：场控换会话（[`voice_floor::Event::Switch`]），「对谁说」忘掉和会话有关的短期状态（最近的
    /// 文字、接话的窗口、「对它说」的开关）。花名册、认人、说过的话照旧；行号的本子里旧的行留着（宿主靠它把迟到的打断
    /// 记回旧的会话），但场控已经忘了它们，不会再因为它们开始一轮。
    Switch {
        /// 换过去的会话里普通的文字要离 AI 上次说完多久（毫秒，施工 LV-17），和换会话一起交给场控；`None` 用场控配置里的。
        plain_after: Option<u64>,
        /// 换过去的会话里一轮最多说多久（毫秒，施工 LV-23），和换会话一起交给场控；`None`、0 没有这道闸。
        speak_max: Option<u64>,
    },
}

/// 交给 [`crate::Heart::step`] 的消息。消息到的时间由 `step` 的参数交进来；听的四种另带人声真实的时刻 `at`（毫秒，和
/// `step` 的时间同一个钟、同一个起点，施工 LV-6），比 `step` 的时间还晚的当成那个时间。
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    /// 听：有人开口了。
    Onset {
        /// 人声真实开口的时刻。
        at: u64,
    },
    /// 听：一个单人片段。
    Piece(Piece),
    /// 听：人声停了一下。
    Pause {
        /// 人声真正停下的时刻。
        at: u64,
    },
    /// 听：停了一下以后又接着说了。
    Resume {
        /// 人声真正接上的时刻。
        at: u64,
    },
    /// 听：这个人声区间结束了。
    Quiet {
        /// 人声真实结束的时刻。
        at: u64,
    },
    /// 认出来的字：`piece` 是 [`crate::Job::Recognize`] 里的编号。
    Transcribed {
        /// 哪一段。
        piece: u64,
        /// 认出来的字，或者认不了的说明。
        result: Result<Transcript, String>,
    },
    /// 头脑的事件。
    Brain(Thought),
    /// 合成好了一句（或者失败了）。
    Synthesized {
        /// 哪一轮。
        round: u64,
        /// 哪一句。
        id: u64,
        /// 声音，或者合成不了的说明。
        result: Result<Clip, String>,
    },
    /// 嘴的事件。
    Mouth(Spoken),
    /// 人的控制。
    Control(Control),
    /// 声音已经有了的一句（施工 LV-12：模型调朗读工具交出的语音）：不再合成，排在这一轮已经交来的文字句子后面，其余和合成好的
    /// 句子一样交给场控。`text` 是它的文字（字幕、没说出来的句子用），可以是空的。
    Voice {
        /// 哪一轮。
        round: u64,
        /// 文字。
        text: String,
        /// 声音和时长。
        clip: Clip,
    },
    /// 一条回答只念头一段（施工 LV-81，场景里）：之后开始的轮照它。
    Brief(bool),
    /// 念之前的禁词（施工 LV-14）：换成这一份词表，空的就是不过滤。
    Banned(Vec<String>),
    /// 文字参与者来了一条（施工 LV-9）：`id` 是这一行的编号（调用者定，和头脑交回的行号不撞），`from` 是发的人。
    Written(Written),
    /// 宿主报这个单位有话可播了（施工 LV-37）：交给场控 `Event::Ready`。
    Ready {
        /// 单位的编号。
        id: String,
    },
    /// 宿主撤掉一个还没开轮的单位（施工 LV-37）：交给场控 `Event::Withdraw`。
    Withdraw {
        /// 单位的编号。
        id: String,
    },
    /// 宿主建一个后续（施工 LV-37）：交给场控 `Event::Follow`。
    Follow {
        /// 单位的编号。
        id: String,
        /// 种类。
        kind: Kind,
    },
    /// 到点了（[`crate::Heart::deadline`] 说的时刻）。
    Tick,
}

/// 说话人的写法：登记的人用名字，自动归出来的人用 `#编号`，认不出的用 [`UNKNOWN`]。
pub(crate) fn label(who: Option<&Who>) -> String {
    who.map_or_else(|| UNKNOWN.to_string(), ToString::to_string)
}
