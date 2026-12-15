//! 持续监听的「听」（施工 LV-1、LV-2）：把 16 kHz 单声道的声音切成一段段单人的片段，认出每段是谁说的。
//!
//! 输入是 `f32` 帧，一次交多少都可以，来源由调用者决定（麦克风、文件）；库本身不打开任何设备。输出是一串 [`Event`]：
//! 有人开口（[`Event::Onset`]）、一个单人片段（[`Event::Piece`]）、人声停了一下和又接着说（[`Event::Pause`]、
//! [`Event::Resume`]，施工 LV-6）、这个人声区间结束（[`Event::Quiet`]）。
//!
//! 做法：人声检测（[`Vad`]）只用来判断「现在有没有人在说话」；人声区间里每 0.5 秒取最近 1.5 秒的声音提取一次声纹
//! （[`Embedder`]），和花名册（[`Roster`]）里的每个人比余弦相似度；区间按 0.5 秒分成小片，每个小片由盖住它的那几个窗
//! 投票，相邻小片的说话人不同就在那里切开，切点挪到前后 0.4 秒里能量最低的地方。只等静音切句时，换人的地方经常落在同
//! 一段里（2026-12-15 在一段双人录音上量过：等 0.6 秒静音时 36.5% 的说话时长落在含两个人的段里）。
//!
//! 换人后不到 1.5 秒的插话（「好的」「嗯」）落不满一个窗，投票切不开。所以一个片段交出去以前还要看它的尾巴：尾巴前面
//! 有一个不短于 120 毫秒的低能量空隙、尾巴本身在 0.4 到 1.5 秒之间时，单独给尾巴提取一次声纹；它在花名册里最像的人不是
//! 这个片段的说话人、并且和那个人的相似度不低于 0.40，就在空隙处切开，尾巴作为单独的片段去认人（[`Piece::tail`]）。
//! 尾巴和谁都不像时不切。
//!
//! 人声检测和声纹提取各隔在一个 trait 后面：测试里换成假的，不依赖模型文件。真的后端（sherpa-onnx 的 Silero 人声检测、
//! 声纹提取）在 `sherpa` 模块里，要开 cargo 特性 `sherpa`；默认不开，不开时库没有第三方依赖。

#[cfg(test)]
mod fake;
mod hear;
mod roster;
#[cfg(feature = "sherpa")]
pub mod sherpa;
mod tally;

use std::fmt;

pub use hear::Hearer;
pub use roster::{NAME_MAX, Person, Roster, Who, cosine};

/// 采样率：一秒多少个采样。
pub const RATE: usize = 16_000;

/// 人声检测：只回答「现在有没有人在说话」。
///
/// 库按 [`Config::hop`] 一块一块地交声音，每交一块问一次 [`Vad::speaking`]。真的检测器（Silero）判断有延迟：开口以后要
/// 连着说一会儿才报「在说」，说完以后要静一会儿才报「不说了」。这两段延迟由 [`Vad::lead`]、[`Vad::lag`] 告诉库，库据此
/// 把人声区间的起止往回挪。
pub trait Vad {
    /// 交一块声音。
    fn accept(&mut self, samples: &[f32]);
    /// 交完刚才那一块以后，现在是不是有人在说话。
    fn speaking(&self) -> bool;
    /// 头一次报「在说」时，真正开口的地方比刚交的那一块的开头还早多少个采样。
    fn lead(&self) -> usize {
        0
    }
    /// 头一次报「不说了」时，真正说完的地方比刚交的那一块的开头还早多少个采样。
    fn lag(&self) -> usize {
        0
    }
    /// 交完刚才那一块以后，这一刻是不是有人声（施工 LV-6）。和 [`Vad::speaking`] 的区别是只要静了很短的一会儿（真后端是
    /// 0.1 秒）就报「没有」：库据此报 [`Event::Pause`]、[`Event::Resume`]。默认交回 [`Vad::speaking`]（不报停顿）。
    fn voiced(&self) -> bool {
        self.speaking()
    }
    /// [`Vad::voiced`] 头一次报「没有」时，人声真正停下的地方比刚交的那一块的开头早多少个采样。默认交回 [`Vad::lag`]。
    fn pause_lag(&self) -> usize {
        self.lag()
    }
    /// [`Vad::voiced`] 重新报「有」时，人声真正接上的地方比刚交的那一块的开头早多少个采样。默认交回 [`Vad::lead`]。
    fn resume_lead(&self) -> usize {
        self.lead()
    }
}

/// 声纹提取：对任意一段采样算一个声纹向量。太短算不出来的交回 `None`。
pub trait Embedder {
    /// 算 `samples` 的声纹向量。
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>>;
}

/// 把握程度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confidence {
    /// 确定：和最像的人相似度不低于 [`Config::sure`]，并且比第二像的人至少高 [`Config::margin`]（只认识一个人时只看
    /// 前一条）；或者是这一段新开的人。
    Sure,
    /// 可能：相似度在 [`Config::maybe`] 和 [`Config::sure`] 之间，或者领先不到 [`Config::margin`]；太短的片段沿用上一个
    /// 片段的说话人时也记这一档。
    Likely,
    /// 不确定：相似度低于 [`Config::maybe`]，并且这一段不够条件新开一个人。说话人是 `None`。
    Unsure,
}

/// 一个单人片段。打印（`{:?}`）时声音只写有多少个采样。
#[derive(Clone, PartialEq)]
pub struct Piece {
    /// 开始的采样位置（从头一帧起算）。
    pub start: u64,
    /// 结束的采样位置（不含）。
    pub end: u64,
    /// 这一段的声音。
    pub audio: Vec<f32>,
    /// 说话人；不确定的是 `None`。
    pub speaker: Option<Who>,
    /// 把握程度。
    pub confidence: Confidence,
    /// 和最像的那个人的余弦相似度；没有算声纹（太短）或者花名册是空的时候是 `None`。
    pub similarity: Option<f32>,
    /// 和第二像的那个人的余弦相似度；花名册里不到两个人时是 `None`。
    pub runner_up: Option<f32>,
    /// 说话人是不是这一段新开的。
    pub new_speaker: bool,
    /// 这一段是不是从前一个片段的尾巴上补切下来的（换人后的短插话）。
    pub tail: bool,
}

impl fmt::Debug for Piece {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Piece")
            .field("start", &self.start)
            .field("end", &self.end)
            .field("audio", &format_args!("<{} samples>", self.audio.len()))
            .field("speaker", &self.speaker)
            .field("confidence", &self.confidence)
            .field("similarity", &self.similarity)
            .field("runner_up", &self.runner_up)
            .field("new_speaker", &self.new_speaker)
            .field("tail", &self.tail)
            .finish()
    }
}

/// 听到了什么。
///
/// 一个人声区间里事件的先后（施工 LV-6）：[`Event::Onset`]，然后 [`Event::Pause`]、[`Event::Resume`] 交替出现零次或者多次，
/// 可以停在 [`Event::Pause`] 上，最后是 [`Event::Quiet`]；[`Event::Piece`] 夹在中间任何地方。不到 [`Config::onset`] 就结束的
/// 区间没有 [`Event::Onset`]，也没有停顿，只有片段和 [`Event::Quiet`]。同一个区间里每个事件的 `at` 不小于上一个事件的
/// `at`，不大于报它时的位置（[`Hearer::position`]）。区间到了 [`Config::max_talk`] 被强制切开时不另报开口，接着算同一个区间。
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// 有人开口了：人声连续 [`Config::onset`]。一个人声区间只报一次。`at` 是区间开始的采样位置。
    Onset {
        /// 区间开始的采样位置。
        at: u64,
    },
    /// 一个单人片段。
    Piece(Piece),
    /// 人声停了一下（[`Vad::voiced`] 报「没有」，区间还没有结束）。只在报过 [`Event::Onset`] 的区间里报。
    Pause {
        /// 扣掉滞后以后，人声真正停下的采样位置。
        at: u64,
    },
    /// 停了一下以后人声又接着说了。只跟在 [`Event::Pause`] 后面。
    Resume {
        /// 扣掉滞后以后，人声真正接上的采样位置。
        at: u64,
    },
    /// 这个人声区间结束了。`at` 是区间结束的采样位置。
    Quiet {
        /// 区间结束的采样位置。
        at: u64,
    },
}

/// 所有的门槛和长度。长度都是采样数。默认值是开工前照 2026-12-15 那次量测定的，不为了某一段录音的结果去改。
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// 「确定」要的相似度：0.55。
    pub sure: f32,
    /// 「确定」要比第二像的人领先多少：0.15。
    pub margin: f32,
    /// 「可能」要的相似度，也是窗投票时算「认得这个人」的门槛、新开一个人时「不像任何人」的门槛：0.40。
    pub maybe: f32,
    /// 逐窗认人的窗长：1.5 秒。人声区间短于它时整个区间提取一次声纹。
    pub window: usize,
    /// 窗的步长，也是小片的长度：0.5 秒。
    pub step: usize,
    /// 切点在估出来的位置前后多远里找能量最低的地方：0.4 秒。
    pub cut_search: usize,
    /// 找能量最低的地方时，按多长一格算能量：10 毫秒。
    pub energy_frame: usize,
    /// 人声连续多久算有人开口：0.3 秒。
    pub onset: usize,
    /// 片段短于它就不提取声纹：0.4 秒。
    pub too_short: usize,
    /// 太短的片段离上一个片段结束不到这么久，就沿用上一个片段的说话人：1 秒。
    pub follow_gap: usize,
    /// 不像任何已知的人的单人片段，长到这么久才能新开一个人：2 秒。
    pub new_speaker: usize,
    /// 自动归出来的人，确定的片段长到这么久才并进它的声纹：1.5 秒。
    pub learn: usize,
    /// 一个人声区间最长多久，到了就强制切出去：30 秒。
    pub max_talk: usize,
    /// 给一个片段算声纹时最多送进去多长（取中间那一截）：10 秒。onnxruntime 按最长的输入分配内存、不释放，送得越长常驻
    /// 内存越大。
    pub embed_max: usize,
    /// 每次交给人声检测多少个采样：512（Silero 的一个窗）。
    pub hop: usize,
    /// 补切短插话：尾巴前面的低能量空隙至少多长，120 毫秒。
    pub tail_gap: usize,
    /// 补切短插话：尾巴（空隙以后到片段结尾）至少多长，0.4 秒。
    pub tail_min: usize,
    /// 补切短插话：尾巴最多多长，1.5 秒。
    pub tail_max: usize,
    /// 补切短插话：尾巴在花名册里最像的人不是这个片段的说话人、并且和那个人的相似度不低于它才切开，0.40（施工 LV-3 收紧，
    /// LV-2 是「尾巴和说话人的相似度低于它就切」）。
    pub tail_other: f32,
    /// 补切短插话时什么算「低能量」：按 [`Config::energy_frame`] 一格算能量（平方和），不高于这个片段各格能量的中位数
    /// 乘以它的算低能量，0.01（低 20 dB）。施工单没有给这个数，是 LV-2 开工时定的。
    pub gap_level: f32,
    /// 花名册里自动归出来的人最多几个，16。满了以后要新开时，顶替最久没有出现的那一个；登记的人不受影响。
    pub auto_max: usize,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            sure: 0.55,
            margin: 0.15,
            maybe: 0.40,
            window: RATE * 3 / 2,
            step: RATE / 2,
            cut_search: RATE * 2 / 5,
            energy_frame: RATE / 100,
            onset: RATE * 3 / 10,
            too_short: RATE * 2 / 5,
            follow_gap: RATE,
            new_speaker: RATE * 2,
            learn: RATE * 3 / 2,
            max_talk: RATE * 30,
            embed_max: RATE * 10,
            hop: 512,
            tail_gap: RATE * 3 / 25,
            tail_min: RATE * 2 / 5,
            tail_max: RATE * 3 / 2,
            tail_other: 0.40,
            gap_level: 0.01,
            auto_max: 16,
        }
    }
}
