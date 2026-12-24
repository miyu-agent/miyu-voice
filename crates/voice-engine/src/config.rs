//! 引擎的配置和各处的上限。

/// 一轮在「说」的流水线上（交给合成、还没合成好）最多排几句：64。满了丢最旧的一句，记一笔。
pub const SPEECH_MAX: usize = 64;
/// 合成好的句子最多记几句：256。满了先忘掉念过的，全是没念的就不收新的。
pub const GIVEN_MAX: usize = 256;
/// 切句时攒着的字最多多少个（按字符算）：4096。到了还切不出一句（例如没合上的代码块），整段按这个长度一截截交出去。
pub const SPLIT_MAX: usize = 4096;
/// 运行时：进来的声音最多攒多少个采样：16 kHz 的 10 秒。满了丢最旧的块。
pub const AUDIO_MAX: usize = 160_000;
/// 运行时：交给心脏的字最多攒几段：1024。满了丢最旧的一段。别的消息一条都不丢：少一条「结束了」，它就再也不开口。
pub const INBOX_MAX: usize = 1024;
/// 运行时：交给嘴的段最多排几段：4（同一时刻只交一句）。
pub const PLAY_MAX: usize = 4;

/// 引擎的配置。默认值是开工前定的，不为了某个测试去改。
#[derive(Debug, Clone, PartialEq)]
pub struct EngineConfig {
    /// AI 的名字（一组，可以是空的）。按读音找有没有叫到它（[`crate::sound::named`]）。
    pub names: Vec<String>,
    /// 认字最多排几段：8。再来的时候丢最旧的那一段并记一笔。
    pub pieces_max: usize,
    /// 合成连着失败几句，这一轮剩下的就不合成：3。
    pub failures_max: u32,
    /// 嘴一直不报念完：一句的时长过了以后再等多久（毫秒），到了当念完：5000。
    pub mouth_late: u64,
}

impl Default for EngineConfig {
    fn default() -> EngineConfig {
        EngineConfig {
            names: Vec::new(),
            pieces_max: 8,
            failures_max: 3,
            mouth_late: 5_000,
        }
    }
}
