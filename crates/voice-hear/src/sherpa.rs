//! 真的后端（cargo 特性 `sherpa`，默认不开）：sherpa-onnx 的 Silero 人声检测和声纹提取。
//!
//! 不开这个特性时库没有第三方依赖，测试换成假的后端，不依赖模型文件。sherpa-onnx 的静态库照仓库的规矩由
//! `tools/sherpa-lib.sh` 下载、校验；模型文件的路径由调用者交进来，这里不下载、不校验。

use std::fmt;

use sherpa_onnx::{
    SileroVadModelConfig, SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig,
    VadModelConfig, VoiceActivityDetector,
};

use crate::{Embedder, RATE, Vad};

/// Silero 的一个窗多少个采样。
const SILERO_WINDOW: usize = 512;
/// 开口以后人声连着多久 Silero 才报「在说」：0.25 秒（同语音助手 listen.rs）。
const MIN_SPEECH: f32 = 0.25;

/// 模型载不进来。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError(&'static str);

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for LoadError {}

/// Silero 人声检测，只用它的「现在有没有人在说话」（`detected`）。
///
/// sherpa-onnx 的人声检测报「在说」时，段的开头记在「刚交的那个窗往前两个窗再往前 `min_speech_duration`」，报「不说了」
/// 时段的结尾记在「现在往前 `min_silence_duration`」。[`Vad::lead`]、[`Vad::lag`] 照这个算。它自己切出来的段默认不留；
/// 回放时要核对库挪出来的起止，可以用 [`Silero::record_segments`] 留最多若干段。
pub struct Silero {
    vad: VoiceActivityDetector,
    min_silence: usize,
    record: usize,
    segments: Vec<(u64, usize)>,
}

impl Silero {
    /// 载入 `model`（`silero_vad.onnx` 的路径）。`min_silence` 是静多久算说完（秒）。
    ///
    /// # Errors
    ///
    /// 模型载不进来时交回 [`LoadError`]。
    pub fn new(model: &str, min_silence: f32) -> Result<Silero, LoadError> {
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(model.to_string()),
                threshold: 0.5,
                min_silence_duration: min_silence,
                min_speech_duration: MIN_SPEECH,
                window_size: 512,
                // 同库里一个人声区间的最长（Config::max_talk 的默认值）。
                max_speech_duration: 30.0,
            },
            sample_rate: 16_000,
            num_threads: 1,
            ..VadModelConfig::default()
        };
        let vad = VoiceActivityDetector::create(&config, 60.0)
            .ok_or(LoadError("the voice activity model could not be loaded"))?;
        Ok(Silero {
            vad,
            min_silence: seconds_to_samples(min_silence),
            record: 0,
            segments: Vec::new(),
        })
    }

    /// 留下 sherpa-onnx 自己切出来的段，最多 `limit` 段（再多的不留）。
    pub fn record_segments(&mut self, limit: usize) {
        self.record = limit;
    }

    /// 留下来的段：开始的采样位置、长度。
    #[must_use]
    pub fn segments(&self) -> &[(u64, usize)] {
        &self.segments
    }
}

impl Vad for Silero {
    fn accept(&mut self, samples: &[f32]) {
        self.vad.accept_waveform(samples);
        // 段只拿来核对：取出来就丢掉，免得它在检测器里越攒越多。
        while let Some(segment) = self.vad.front() {
            if self.segments.len() < self.record {
                let start = u64::try_from(segment.start()).unwrap_or(0);
                self.segments.push((start, segment.samples().len()));
            }
            self.vad.pop();
        }
    }

    fn speaking(&self) -> bool {
        self.vad.detected()
    }

    fn lead(&self) -> usize {
        SILERO_WINDOW + seconds_to_samples(MIN_SPEECH)
    }

    fn lag(&self) -> usize {
        self.min_silence.saturating_sub(SILERO_WINDOW)
    }
}

/// sherpa-onnx 的声纹提取。
pub struct Speaker {
    extractor: SpeakerEmbeddingExtractor,
    calls: usize,
}

impl Speaker {
    /// 载入 `model`（声纹模型的路径），用 `threads` 个线程算。
    ///
    /// # Errors
    ///
    /// 模型载不进来时交回 [`LoadError`]。
    pub fn new(model: &str, threads: i32) -> Result<Speaker, LoadError> {
        let config = SpeakerEmbeddingExtractorConfig {
            model: Some(model.to_string()),
            num_threads: threads,
            ..SpeakerEmbeddingExtractorConfig::default()
        };
        let extractor = SpeakerEmbeddingExtractor::create(&config)
            .ok_or(LoadError("the speaker embedding model could not be loaded"))?;
        Ok(Speaker {
            extractor,
            calls: 0,
        })
    }

    /// 算过几次声纹。
    #[must_use]
    pub fn calls(&self) -> usize {
        self.calls
    }
}

impl Embedder for Speaker {
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        self.calls += 1;
        let stream = self.extractor.create_stream()?;
        stream.accept_waveform(16_000, samples);
        stream.input_finished();
        if !self.extractor.is_ready(&stream) {
            return None;
        }
        self.extractor.compute(&stream)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "几秒钟，非负"
)]
fn seconds_to_samples(seconds: f32) -> usize {
    (seconds.max(0.0) * RATE as f32).round() as usize
}
