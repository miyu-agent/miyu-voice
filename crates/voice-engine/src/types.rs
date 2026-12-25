//! 进出心脏的东西：消息、片段、认出来的字、台本的一行、听到了哪里、一段声音、头脑和嘴报的事件、人的控制。

use std::fmt;

use voice_hear::{Confidence, RATE, Who};
use voice_turn::Patience;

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
    /// 清不清楚：不清楚的不记台本、不回，只记一笔。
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
    /// 是不是主人说的（[`crate::Brain::owners`]）。
    pub owner: bool,
    /// 叫了 AI 的名字（按读音比）。
    pub named: bool,
    /// 按了「对它说」以后说的第一句。
    pub pressed: bool,
    /// 认人的把握程度（施工 LV-6）：「可能」的，头脑写说话人时可以标出来。
    pub confidence: Confidence,
}

/// 念到了哪里：没念完的一轮交给头脑。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Heard {
    /// 完整播完的那几句的文字（照先后）。
    pub done: Vec<String>,
    /// 被停的那一句大约播到的地方：按播了的毫秒数占时长的比例，在这一句的文字里按字符取前面那一截；没有被停的、
    /// 一个字都没播到的是 `None`。
    pub cut: Option<String>,
    /// 被停的那一句没播到的后半截；没有被停的是空的。
    pub rest: String,
    /// 是让它停的，不是有人说话打断的。
    pub stopped: bool,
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

/// 头脑往回报的一轮的事。`round` 是 [`crate::Brain::open`] 给的编号，外面开的一轮由头脑编。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Thought {
    /// 外面开的一轮（子代理的回报、主人在网页上打的字）开始写了，要等手上那一轮的结束报完了再报。
    Foreign {
        /// 哪一轮，和引擎自己开的不重。
        round: u64,
        /// 开它的那条内容的编号。
        id: u64,
        /// 是主人打的字。
        owner: bool,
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
    /// 开始用工具。
    Working {
        /// 哪一轮。
        round: u64,
    },
    /// 一句话并进去成没成（[`crate::Brain::join`]）；没成的就是这一轮已经结束了。每一次都要报。
    Joined {
        /// 哪一轮。
        round: u64,
        /// 哪一句话。
        id: u64,
        /// 成没成。
        joined: bool,
    },
    /// 它选择不说，结束了；前面写过的照念。
    Silent {
        /// 哪一轮。
        round: u64,
    },
    /// 结束了；一句都没写的也是它选择不说。
    Ended {
        /// 哪一轮。
        round: u64,
    },
    /// 出错，结束了。
    Failed {
        /// 哪一轮。
        round: u64,
    },
    /// 有人在界面里按了停止：当「让它停」。
    Stopped {
        /// 哪一轮。
        round: u64,
    },
}

/// 嘴往回报的事件。`id` 是 [`crate::Job::Play`] 里那一次播放的编号。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spoken {
    /// 开始播了。
    Started {
        /// 哪一次。
        id: u64,
    },
    /// 播完了。
    Ended {
        /// 哪一次。
        id: u64,
    },
    /// 被停了。
    Stopped {
        /// 哪一次。
        id: u64,
    },
    /// 出错了。
    Failed {
        /// 哪一次。
        id: u64,
        /// 说明。
        error: String,
    },
}

/// 人的控制。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// 「对它说」开了、关了：开的结束安静期，记下按过（[`Line::pressed`]）。
    Talk(bool),
    /// 「让它停」。
    Stop,
    /// 换了会话（施工 LV-11）：全部停下，以前的内容都不回了，也没有安静期。
    Scene,
}

/// 文字参与者来的一条。`id` 由头脑编，和 [`crate::Brain::record`] 交回的、外面开的一轮的都不重。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Written {
    /// 一条弹幕。
    Chat {
        /// 编号。
        id: u64,
        /// 字：拿去和人说的话比是不是同一件事，不交给头脑。
        text: String,
    },
    /// 一份礼物、一条付费的，和要念到的名字；没有名字可念的是空的。
    Paid {
        /// 编号。
        id: u64,
        /// 名字。
        names: Vec<String>,
    },
    /// 主人自己打的字：当人说的话。
    Owner {
        /// 编号。
        id: u64,
        /// 字。
        text: String,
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
    /// 句子一样。`text` 是它的文字（字幕、没念的句子用），可以是空的。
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
    /// 开始想以前要安静多久（施工 LV-92，场景里）：换成这一份。
    Patience(Patience),
    /// 念之前的禁词（施工 LV-14）：换成这一份词表，空的就是不过滤。
    Banned(Vec<String>),
    /// 文字参与者来了一条（施工 LV-9）。
    Written(Written),
    /// 到点了（[`crate::Heart::deadline`] 说的时刻）。
    Tick,
}

/// 说话人的写法：登记的人用名字，自动归出来的人用 `#编号`，认不出的用 [`UNKNOWN`]。
pub(crate) fn label(who: Option<&Who>) -> String {
    who.map_or_else(|| UNKNOWN.to_string(), ToString::to_string)
}
