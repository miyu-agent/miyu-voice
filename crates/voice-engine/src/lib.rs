//! 对话引擎（施工 LV-4）：把听（`voice-hear`）、什么时候说（`voice-turn`）、说接成一条链。语音会话和多人场合共用。
//!
//! 外面的五样东西都隔在 trait 后面，测试里换成假的：认字（[`Recognizer`]）、头脑（[`Brain`]）、合成（[`Synthesizer`]）、
//! 嘴（[`Mouth`]）、记录（[`Log`]）。
//!
//! 引擎分两层：
//!
//! - **心脏**（[`Heart`]）是同步的：[`Heart::step`] 收「现在的毫秒数」和一条消息（[`Msg`]），自己不看钟、不起线程、
//!   不等任何东西；[`Heart::deadline`] 说下一次该叫它的时刻。什么时候听、想、说、做由它拿着的 `voice_turn::Turn` 定，它把
//!   消息变成那里的事件，把那里的动作变成对头脑、嘴、记录的调用；要花时间的事（认字、合成、播一段）交回成一件件 [`Job`]，由外面的线程去做，做完再作为
//!   消息交回来。绝大多数测试打在心脏上，时间由测试给。
//! - **运行时**（[`Engine`]）是薄的一层：几个线程和真的钟。线程之间只用有上限的队列，满了丢最旧的声音、字并记一笔；
//!   [`Engine::shutdown`] 让所有线程退出。
//!
//! 时间一律是毫秒。片段的起止从声音的采样位置换算（[`Piece::from_hear`]），和心脏的钟用同一个起点。
//!
//! AI 的名字只从配置进来（[`EngineConfig::names`]），库里不写死任何名字；这里也不写任何给模型看的字。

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
pub use config::{AUDIO_MAX, EngineConfig, GIVEN_MAX, INBOX_MAX, PLAY_MAX, SPEECH_MAX, SPLIT_MAX};
pub use entry::{Entry, Lost, RoundState, Stale};
pub use heart::{Heart, HeartHeld, Job};
pub use runtime::{Engine, Handle, Parts};
pub use split::Splitter;
pub use types::{
    Clip, Control, Heard, Line, Msg, Piece, Played, Speakable, Spoken, Thought, Transcript,
    UNKNOWN, Written,
};

pub use voice_turn::Patience;

use voice_turn::Outcome;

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
/// 不然心脏跟着卡住。照叫的先后做。头脑往回报的事（[`Thought`]）由调用者交给引擎（[`Handle::brain`]）。
///
/// 头脑保证：打断的一轮真的停了才开下一轮；没被打断的轮最后恰好报一个结束（模型一直不回的照出错报）；每一次并进去都报成没成。
pub trait Brain {
    /// 记下一行台本，交回这一行的编号。
    fn record(&mut self, line: &Line) -> u64;
    /// 开一轮，把 `items` 一起交给它：`owner` 是全是主人说的，`names` 是上一次没念到、要补的名字，`unheard`
    /// 是里面哪几条上一次的回答被打断了，一整句都没念完。交不出去的回假。
    fn open(
        &mut self,
        round: u64,
        items: &[u64],
        owner: bool,
        names: &[String],
        unheard: &[u64],
    ) -> bool;
    /// 打断这一轮。
    fn interrupt(&mut self, round: u64);
    /// 把这一句话并进这一轮，成没成报 [`Thought::Joined`]。交不出去的回假，不用报。
    fn join(&mut self, round: u64, id: u64) -> bool;
    /// 这一条内容的结局，每一条恰好一次。
    fn settle(&mut self, id: u64, outcome: Outcome);
    /// 这一轮没念完：念到哪里被停下的（没有停在半句上的不带），和一个字都没念的几句。总在开下一轮以前叫。`lost` 是念不出来的几
    /// 句（带了禁词、合成不出来、放不下），和有没有人说话无关；带 `heard` 的都在 `unsaid` 里，不分开。
    fn cut(&mut self, round: u64, heard: Option<&Heard>, unsaid: &[String], lost: &[String]);
    /// 主人的名字，和说话人的标签照原样比，还要把握够；一个都没有登记的是空的。`None` 是只有主人一个人在（主人私聊），谁说的
    /// 都算主人。
    fn owners(&self) -> Option<Vec<String>>;
}

/// 合成：一句文字 → 一段声音和它的时长。阻塞，只在合成的线程上叫，一次一句、照先后。
pub trait Synthesizer {
    /// 合成 `text`（已经过了「念得出来」的转换）。
    ///
    /// # Errors
    ///
    /// 合成不了：交回一句说明。心脏跳过这一句、记一笔；连着失败 [`EngineConfig::failures_max`] 句，这一轮剩下的不合成；一句都没合成出来的，这
    /// 一轮当出错。
    fn synthesize(&mut self, text: &str) -> Result<Clip, String>;
}

/// 嘴：播一段、停下、报播到哪里。
///
/// [`Mouth::play`] 阻塞到播完，只在嘴的线程上叫；另外两个在心脏的线程上叫，要能在播的同时叫，并且马上回。
pub trait Mouth {
    /// 播一段，播完（或者被 [`Mouth::stop`] 停了、出错了）才回。
    fn play(&self, clip: &Clip) -> Played;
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
