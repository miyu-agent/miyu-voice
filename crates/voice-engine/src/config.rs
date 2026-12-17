//! 引擎的配置和各处的上限。

use voice_floor::FloorConfig;

/// 一轮在「说」的流水线上（交给合成、还没交给场控）最多排几句：64，和场控一轮排着的句子一样多。满了丢最旧的一句（记一笔，
/// 告诉头脑没说出来）。
pub const SPEECH_MAX: usize = 64;
/// 交给场控的句子最多记几句（「听到了哪里」要用它们的文字）：256，和场控记着的完整播完的句子一样多。
pub const GIVEN_MAX: usize = 256;
/// 台本的行（编号 → 说话人）最多记几行：256。
pub const LINES_MAX: usize = 256;
/// 切句时攒着的字最多多少个（按字符算）：4096。到了还切不出一句（例如没合上的代码块），整段按这个长度一截截交出去。
pub const SPLIT_MAX: usize = 4096;
/// 最近停下的句子编号最多记几个：16。
pub const STOPPED_MAX: usize = 16;
/// 运行时：进来的声音最多攒多少个采样：16 kHz 的 10 秒。满了丢最旧的块。
pub const AUDIO_MAX: usize = 160_000;
/// 运行时：交给心脏的消息最多攒几条：1024。满了丢最旧的。
pub const INBOX_MAX: usize = 1024;
/// 运行时：交给嘴的段最多排几段：4（场控同一时刻只交一句）。
pub const PLAY_MAX: usize = 4;

/// 引擎的配置。默认值是开工前定的，不为了某个测试去改。
#[derive(Debug, Clone, PartialEq)]
pub struct EngineConfig {
    /// AI 的名字（一组，可以是空的）。按文字找有没有叫到它（LV-2 的兜底函数）。
    pub names: Vec<String>,
    /// 压低时的音量：0.25。
    pub duck: f32,
    /// 认字最多排几段：8。再来的时候丢最旧的那一段并记一笔。
    pub pieces_max: usize,
    /// 合成连着失败几句，这一轮剩下的就不合成：3。
    pub failures_max: u32,
    /// 一轮里连着几次模型的回答只有工具调用、没有任何要说的句子，就收住这一轮：4（施工 LV-19）。交过一句要说的话（包括被禁词
    /// 拿掉的、朗读工具交来的）清零；主人直接对它说的轮（[`crate::Thought::Direct`]）不收。不是用户设置。
    pub runaway: u32,
    /// 文字参与者来了一条时，紧接着替宿主报好（施工 LV-36 的临时做法，施工 LV-37 改成开关）：开着时文字一到就算有话可播，
    /// 场控开轮时宿主才去请求模型；关着时等宿主写出第一句再报好（`crate::Handle::ready`）。默认开着；宿主接上「写好了再报」
    /// （施工 D 步）以后关掉，再拿掉这个开关。
    pub ready_on_write: bool,
    /// 场控的配置。
    pub floor: FloorConfig,
    /// 「对谁说」的配置。
    pub whom: voice_floor::Config,
    /// 场控的随机数种子。
    pub seed: u64,
}

impl Default for EngineConfig {
    fn default() -> EngineConfig {
        EngineConfig {
            names: Vec::new(),
            duck: 0.25,
            pieces_max: 8,
            failures_max: 3,
            runaway: 4,
            ready_on_write: true,
            floor: FloorConfig::default(),
            whom: voice_floor::Config::default(),
            seed: 0,
        }
    }
}
