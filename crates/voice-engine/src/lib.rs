//! 对话引擎（施工 LV-4）：把听（`voice-hear`）、对谁说和场控（`voice-floor`）、说接成一条链。语音会话和多人场合共用。
//!
//! 外面的五样东西都隔在 trait 后面，测试里换成假的：认字（[`Recognizer`]）、头脑（[`Brain`]）、合成（[`Synthesizer`]）、
//! 嘴（[`Mouth`]）、记录（[`Log`]）。
//!
//! 引擎分两层：
//!
//! - **心脏**（[`Heart`]）是同步的：[`Heart::step`] 收「现在的毫秒数」和一条消息（[`Msg`]），自己不看钟、不起线程、
//!   不等任何东西；[`Heart::deadline`] 说下一次该叫它的时刻。它拥有「对谁说」和场控，把消息变成场控的事件，把场控的动作
//!   变成对头脑、嘴、记录的调用；要花时间的事（认字、合成、播一段）交回成一件件 [`Job`]，由外面的线程去做，做完再作为
//!   消息交回来。绝大多数测试打在心脏上，时间由测试给。
//! - **运行时**（[`Engine`]）是薄的一层：几个线程和真的钟。线程之间只用有上限的队列，满了丢最旧的并记一笔；
//!   [`Engine::shutdown`] 让所有线程退出。
//!
//! 时间一律是毫秒。片段的起止从声音的采样位置换算（[`Piece::from_hear`]），和心脏的钟用同一个起点。
//!
//! AI 的名字只从配置进来（[`EngineConfig::names`]），库里不写死任何名字；这里也不写任何给模型看的字：头脑收到的
//! 「当前情况」是场控的结构（`voice_floor::Situation`）。

mod aside;
mod banned;
mod config;
mod entry;
mod heart;
pub mod hush;
mod runtime;
pub mod sound;
mod split;
mod types;

pub use banned::{BANNED_MAX, Banned};
pub use config::{
    AUDIO_MAX, EngineConfig, GIVEN_MAX, INBOX_MAX, LINES_MAX, PLAY_MAX, SPEECH_MAX, SPLIT_MAX,
    STOPPED_MAX,
};
pub use entry::{Entry, Lost, RoundState, Stale};
pub use heart::{Heart, HeartHeld, Job};
pub use runtime::{Engine, Handle, Parts};
pub use split::Splitter;
pub use types::{
    Clip, Control, Heard, Line, Msg, Piece, Played, Speakable, Spoken, Thought, Transcript, UNKNOWN,
};

use voice_floor::Start;

/// 一句切好的话去掉括号里的旁白（施工 LV-21）以后还有没有要念的字（字母、数字、汉字等）：引擎切句以后照这个决定交不交给
/// 合成；宿主判「写出第一句了没有」也照它（施工 LV-37）。
#[must_use]
pub fn speaks(sentence: &str) -> bool {
    match aside::strip(sentence) {
        None => aside::has_words(sentence),
        Some(rest) => aside::has_words(&rest),
    }
}

/// 认字：一段 16 kHz 单声道的声音 → 文字，以及清不清楚。阻塞，只在认字的线程上叫。
pub trait Recognizer {
    /// 认 `audio`。
    ///
    /// # Errors
    ///
    /// 认不了（后端出错）：交回一句说明，心脏只记一笔，这一段不记台本。
    fn transcribe(&mut self, audio: &[f32]) -> Result<Transcript, String>;
}

/// 头脑：记台本、跑一轮一轮的回答。在心脏的线程上叫，**每个方法都要马上回**（要连网的放进自己的队列再回），
/// 不然心脏跟着卡住。头脑往回报的事件（[`Thought`]）由调用者交给引擎（[`Handle::brain`]）。
pub trait Brain {
    /// 记下一行台本（谁、什么时候、说了什么、对谁说的），交回这一行的编号。
    fn record(&mut self, line: &Line) -> String;
    /// 开始一轮：带着轮的编号、原因、回哪几行（[`Brain::record`] 交回的编号）、当前情况。
    fn start(&mut self, start: &Start);
    /// 正有一轮在跑时人又对 AI 说了几行：由它定怎么接，每叫一次回一次 [`Thought::Took`]。`quiet`：这一轮还没有出声，可以重
    /// 来（施工 LV-83）；并进去的另外要回 [`Thought::Revised`]，说以前写的还要不要。
    fn merge(&mut self, round: u64, lines: &[String], quiet: bool);
    /// 打断一轮，带着听到了哪里。
    fn interrupt(&mut self, round: u64, heard: &Heard);
    /// 收住一轮（施工 LV-19：光调工具、一直不说话）：和打断一样让这一轮停下，但是没有人打断它，不记「听到了哪里」。
    fn cancel(&mut self, round: u64);
    /// 这一轮里这几句没说出来（照先后）。
    fn unsaid(&mut self, round: u64, texts: &[String]);
    /// 场上空了，请写这几条文字的回答（施工 LV-70）：合成一个单位，编号是头一条的；写出话来照它报好（[`Handle::ready`]），
    /// 写不出来的撤掉（[`Handle::withdraw`]）。`ids` 是 [`Handle::write`] 给的编号，照交来的先后，不会是空的。
    fn invite(&mut self, _ids: &[String]) {}
    /// 请了的这个单位收回（施工 LV-70）：还没播出第一句，有人说话了。停下在写的、扔掉写好的，这几条之后会再请或者交
    /// [`Brain::late`]。已经为它开了轮的，接着会 [`Brain::cancel`] 那一轮。
    fn recall(&mut self, _id: &str) {}
    /// 这几条文字不回了（施工 LV-70）：等得太久、等着的太多，或者收回的次数到了。
    fn late(&mut self, _ids: &[String]) {}
    /// 麦克风这一头有人口头让它停（施工 LV-47 乙）：引擎已经交场控「让它停」，头脑照「让它停」收拾它那一头（在写的回答）。
    fn hushed(&mut self) {}
    /// 主人的名字（施工 LV-47 乙：口头让它停时，名单不空只认名单里的人；空的谁说都认）。和说话人的标签照原样比。
    fn owners(&self) -> Vec<String> {
        Vec::new()
    }
}

/// 合成：一句文字 → 一段声音和它的时长。阻塞，只在合成的线程上叫，一次一句、照先后。
pub trait Synthesizer {
    /// 合成 `text`（已经过了「念得出来」的转换）。
    ///
    /// # Errors
    ///
    /// 合成不了：交回一句说明。心脏跳过这一句、记一笔；连着失败 [`EngineConfig::failures_max`] 句，这一轮剩下的不合成。
    fn synthesize(&mut self, text: &str) -> Result<Clip, String>;
}

/// 嘴：播一段、调音量、停下、报播到哪里。
///
/// [`Mouth::play`] 阻塞到播完，只在嘴的线程上叫；另外三个在心脏的线程上叫，要能在播的同时叫，并且马上回。
pub trait Mouth {
    /// 播一段，播完（或者被 [`Mouth::stop`] 停了、出错了）才回。
    fn play(&self, clip: &Clip) -> Played;
    /// 调音量：0.0 到 1.0。对正在播的那一段立刻生效，以后的每一段也用它。
    fn set_volume(&self, volume: f32);
    /// 停下正在播的那一段。
    fn stop(&self);
    /// 正在播的那一段已经播了多少毫秒；没有在播时交回 `None`。
    fn position(&self) -> Option<u64>;
}

/// 记录：收一条条结构化的记录。在心脏的线程上叫，要马上回。
pub trait Log {
    /// 收一条。
    fn record(&mut self, entry: &Entry);
}
