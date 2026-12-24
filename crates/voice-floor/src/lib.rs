//! 对话引擎里确定性的那一部分：「对谁说」（施工 LV-2）和场控（施工 LV-3，[`Floor`]）。
//!
//! 「对谁说」判断一句话是对 AI、对文字参与者、对别的人说的，还是不确定。场控管话语权：什么时候让 AI 说、说之前停多久、
//! 什么时候让它停；它用「对谁说」的判断和按读音比的函数（致谢有没有说到名字）。两样都是确定性的，自己不看钟、不做输入输出。
//!
//! 下面是「对谁说」。
//! 输入是调用者交来的事件（[`Input`]），按发生的先后交；时间一律是毫秒，起点由调用者定，同一个 [`Whom`] 里要用同一个
//! 起点。每交一个「说了一句」（[`Utterance`]）交回一个判断（[`Verdict`]），带着依据（[`Basis`]）。
//!
//! 规则从上到下，命中就停（数都是 [`Config`] 的默认值）：
//!
//! 1. 「对它说」的开关开着：对 AI。开着时 15 秒没有人说话就自动关掉。
//! 2. 声音里听到了 AI 的名字（[`Utterance::named`]）：对 AI。
//! 3. AI 刚对这个人说完，这个人接话：对 AI。说完后 8 秒内；AI 以问句结尾时 15 秒内。AI 那一段没有写明对谁、
//!    而最近 5 分钟只听到过一个人时，也算对这个人。「让它停」以后不算接话（[`Whom::hush`]，施工 LV-69）。
//! 4. 说的话和最近 30 秒里某一条文字读音相近：对文字参与者，带着回的是哪一条。
//! 5. 最近 20 秒里，这个人和另一个人的声音交替出现了至少两个来回，都没有叫名字：对别的人。
//! 6. 以上都不是：不确定。
//!
//! 只用不花时间的确定性信号；判不出来的留给后面的场控和主模型。AI 的名字由调用者交进来，库里不写死任何名字。
//! 没有声音上的名字检测时，调用者可以用 [`named`] 按文字兜底，把结果填进 [`Utterance::named`]。

mod floor;
mod sound;
mod whom;

pub use floor::{
    Action, DONE_MAX, Event, Floor, FloorConfig, Held, Judged, Kind, Mode, Note, Odd, POSTS_MAX,
    Previous, QUEUE_MAX, RECENT_MAX, Reached, Reason, Row, SENTENCE_TEXT_MAX, SPOKEN_TEXT_MAX,
    Sentence, Situation, Span, Start, State, Took, WORDS_MAX, What, Why, Written,
};
pub use sound::named;
pub use whom::Whom;

/// 编号、名字最多留多少个字（按字符算，不按字节）：说话人、文字参与者、文字的编号都照这个截。
pub const ID_MAX: usize = 64;

/// 一条文字最多留多少个音节：再长的只留前面这么多，读音相近按留下的这些算。
pub const POST_SYLLABLES: usize = 64;

/// 说的一句话最多比多少个音节：再长的只比前面这么多。
pub const SPOKEN_SYLLABLES: usize = 512;

/// 一句话从哪里来。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// 屋里的麦克风。
    Room,
    /// 连麦（从网络上进来的另一个人的声音）。
    Call,
}

/// 说了一句。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Utterance {
    /// 说话人的编号，由调用者定（例如花名册里的名字）。认不出是谁时也给一个编号，并且把 `confident` 记成 `false`。
    pub speaker: String,
    /// 认人的把握够不够。不够的这一句不按「接话」（第 3 条）判，也不参加「交替说话」（第 5 条）的计数；它的说话人
    /// 仍然算「最近听到过的声音」。
    pub confident: bool,
    /// 开始的时间（毫秒）。
    pub start: u64,
    /// 结束的时间（毫秒）。
    pub end: u64,
    /// 识别出来的文字；没有识别的是 `None`，这时不按读音比（第 4 条）。
    pub text: Option<String>,
    /// 声音里听没听到 AI 的名字。
    pub named: bool,
    /// 从哪里来。
    pub source: Source,
}

/// 文字参与者发了一条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    /// 是谁发的。
    pub from: String,
    /// 文字。
    pub text: String,
    /// 时间（毫秒）。
    pub at: u64,
    /// 这一条的编号。
    pub id: String,
}

/// AI 说完了一段。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// 是对谁说的（说话人的编号）；没有写明的是 `None`。
    pub to: Option<String>,
    /// 什么时候说完（毫秒）。
    pub at: u64,
    /// 是不是以问句结尾。
    pub question: bool,
}

/// 交给 [`Whom::feed`] 的事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// 说了一句。
    Utterance(Utterance),
    /// 文字参与者发了一条。
    Post(Post),
    /// AI 说完了一段。
    Reply(Reply),
    /// 「对它说」的开关：开或者关。
    Address {
        /// 开着没有。
        on: bool,
        /// 时间（毫秒）。
        at: u64,
    },
}

/// 对谁说。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum To {
    /// 对 AI。
    Ai,
    /// 对文字参与者：回的是编号为 `id` 的那一条，那一条是 `from` 发的。
    Post {
        /// 那一条的编号。
        id: String,
        /// 那一条是谁发的。
        from: String,
    },
    /// 对别的人：人和人在聊。
    Other,
    /// 不确定。
    Unsure,
}

/// 判断的依据：命中的是哪一条规则。
#[derive(Debug, Clone, PartialEq)]
pub enum Basis {
    /// 第 1 条：「对它说」的开关开着。
    Address,
    /// 第 2 条：声音里听到了 AI 的名字。
    Name,
    /// 第 3 条：AI 刚说完，这个人接话。
    Reply {
        /// AI 那一段是不是以问句结尾（时限是不是按问句的算）。
        question: bool,
        /// AI 那一段没有写明对谁，是按「最近只听到过这一个人」算的。
        lone: bool,
    },
    /// 第 4 条：和那一条文字读音相近。
    Resemble {
        /// 相近的程度：最长公共子序列占那一条文字的多少（不到 4 个音节、整个连续出现的记 1）。
        ratio: f32,
    },
    /// 第 5 条：这个人和另一个人交替说话。
    Alternation {
        /// 另一个人的编号。
        with: String,
        /// 两个人一共轮了几段（同一个人连着说的算一段）。
        turns: usize,
    },
    /// 第 6 条：以上都不是。
    Nothing,
}

/// 一个判断。
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// 对谁说。
    pub to: To,
    /// 依据。
    pub basis: Basis,
}

/// 所有的时限、门槛和上限。时间都是毫秒。默认值是开工前定的，不为了某个测试或者某一段录音去改。
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// 「对它说」的开关开着时，多久没有人说话就自动关掉：15 秒。
    pub address_idle: u64,
    /// AI 说完以后，多久以内接话算对 AI：8 秒。
    pub reply: u64,
    /// AI 以问句结尾时，多久以内接话算对 AI：15 秒。
    pub reply_question: u64,
    /// 「最近只听到过一个人」「最近有没有听到过第二个人」看多久：5 分钟。
    pub lone: u64,
    /// 读音相近只看最近多久的文字：30 秒。
    pub post_window: u64,
    /// 交替说话只看最近多久：20 秒。
    pub alternation: u64,
    /// 交替说话至少几个来回：2。一个来回是一个人说、另一个人接，也就是两段。
    pub rounds: usize,
    /// 文字有这么多个音节以上时按最长公共子序列比，不到的必须整个连续出现：4。
    pub short_post: usize,
    /// 最长公共子序列占文字那一条的多少以上算相近：0.80。
    pub resemble: f32,
    /// 最多留多少条文字（再加上 [`Config::post_window`] 的时限）：256。
    pub posts_max: usize,
    /// 最多留多少句话（再加上 [`Config::lone`]、[`Config::alternation`] 里长的那个时限）：512。
    pub turns_max: usize,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            address_idle: 15_000,
            reply: 8_000,
            reply_question: 15_000,
            lone: 300_000,
            post_window: 30_000,
            alternation: 20_000,
            rounds: 2,
            short_post: 4,
            resemble: 0.80,
            posts_max: 256,
            turns_max: 512,
        }
    }
}
