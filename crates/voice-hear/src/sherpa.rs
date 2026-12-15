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
/// 第二个检测器（[`Vad::voiced`]）静多久算「停了一下」：0.1 秒（施工 LV-6；2026-12-15 定，第一轮是 0.2 秒）。
pub const PAUSE: f32 = 0.1;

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
///
/// 里面有两个检测器，用同一个模型文件（施工 LV-6）：一个静 `min_silence` 秒算说完（[`Vad::speaking`]），另一个静
/// [`PAUSE`] 秒就算停了一下（[`Vad::voiced`]），别的参数一样。两个开口的时刻一样，[`Vad::resume_lead`] 和 [`Vad::lead`]
/// 同一个算法；[`Vad::pause_lag`] 照第二个的静音长度算。
pub struct Silero {
    vad: VoiceActivityDetector,
    /// 第二个检测器；[`Silero::with_pause`] 交 `None` 时没有，[`Vad::voiced`] 交回 [`Vad::speaking`]。
    pause: Option<VoiceActivityDetector>,
    min_silence: usize,
    pause_silence: usize,
    record: usize,
    segments: Vec<(u64, usize)>,
    pause_segments: Vec<(u64, usize)>,
}

impl Silero {
    /// 载入 `model`（`silero_vad.onnx` 的路径）。`min_silence` 是静多久算说完（秒）；第二个检测器静 [`PAUSE`] 秒算停了一下。
    ///
    /// # Errors
    ///
    /// 模型载不进来时交回 [`LoadError`]。
    pub fn new(model: &str, min_silence: f32) -> Result<Silero, LoadError> {
        Silero::with_pause(model, min_silence, Some(PAUSE))
    }

    /// 同 [`Silero::new`]，第二个检测器静 `pause` 秒算停了一下；`None` 是不要第二个检测器（回放时量它多花的处理时间、
    /// 试别的静音长度用）。
    ///
    /// # Errors
    ///
    /// 模型载不进来时交回 [`LoadError`]。
    pub fn with_pause(
        model: &str,
        min_silence: f32,
        pause: Option<f32>,
    ) -> Result<Silero, LoadError> {
        let vad = detector(model, min_silence)?;
        let pause_vad = pause.map(|pause| detector(model, pause)).transpose()?;
        Ok(Silero {
            vad,
            pause: pause_vad,
            min_silence: seconds_to_samples(min_silence),
            pause_silence: seconds_to_samples(pause.unwrap_or(min_silence)),
            record: 0,
            segments: Vec::new(),
            pause_segments: Vec::new(),
        })
    }

    /// 留下 sherpa-onnx 自己切出来的段，最多 `limit` 段（再多的不留）。两个检测器各留各的。
    pub fn record_segments(&mut self, limit: usize) {
        self.record = limit;
    }

    /// 留下来的段：开始的采样位置、长度。
    #[must_use]
    pub fn segments(&self) -> &[(u64, usize)] {
        &self.segments
    }

    /// 第二个检测器留下来的段（没有第二个检测器时是空的）。
    #[must_use]
    pub fn pause_segments(&self) -> &[(u64, usize)] {
        &self.pause_segments
    }
}

/// 建一个检测器：静 `min_silence` 秒算说完，别的参数两个检测器一样。
fn detector(model: &str, min_silence: f32) -> Result<VoiceActivityDetector, LoadError> {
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
    VoiceActivityDetector::create(&config, 60.0)
        .ok_or(LoadError("the voice activity model could not be loaded"))
}

/// 交一块声音，把它切出来的段取出来：留到 `kept` 里（最多 `limit` 段），其余丢掉，免得在检测器里越攒越多。
fn drain(vad: &VoiceActivityDetector, samples: &[f32], kept: &mut Vec<(u64, usize)>, limit: usize) {
    vad.accept_waveform(samples);
    while let Some(segment) = vad.front() {
        if kept.len() < limit {
            let start = u64::try_from(segment.start()).unwrap_or(0);
            kept.push((start, segment.samples().len()));
        }
        vad.pop();
    }
}

impl Vad for Silero {
    fn accept(&mut self, samples: &[f32]) {
        drain(&self.vad, samples, &mut self.segments, self.record);
        if let Some(pause) = &self.pause {
            drain(pause, samples, &mut self.pause_segments, self.record);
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

    fn voiced(&self) -> bool {
        self.pause
            .as_ref()
            .map_or_else(|| self.speaking(), VoiceActivityDetector::detected)
    }

    fn pause_lag(&self) -> usize {
        self.pause_silence.saturating_sub(SILERO_WINDOW)
    }

    fn resume_lead(&self) -> usize {
        self.lead()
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
