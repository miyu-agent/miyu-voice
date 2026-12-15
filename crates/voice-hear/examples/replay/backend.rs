//! 真的后端：sherpa-onnx 的 Silero 人声检测、声纹提取、SenseVoice 识别。只在回放工具里用，库和测试都不依赖它们。

use sherpa_onnx::{
    OfflineRecognizer, OfflineRecognizerConfig, OfflineSenseVoiceModelConfig, SileroVadModelConfig,
    SpeakerEmbeddingExtractor, SpeakerEmbeddingExtractorConfig, VadModelConfig,
    VoiceActivityDetector,
};
use voice_hear::{Embedder, RATE, Vad};

/// Silero 的一个窗多少个采样。
const SILERO_WINDOW: usize = 512;
/// 开口以后人声连着多久 Silero 才报「在说」：0.25 秒（同语音助手 listen.rs）。
const MIN_SPEECH: f32 = 0.25;

/// Silero 人声检测，只用它的「现在有没有人在说话」（`detected`）。
///
/// sherpa-onnx 的人声检测报「在说」时，段的开头记在「刚交的那个窗往前两个窗再往前 `min_speech_duration`」，报「不说了」
/// 时段的结尾记在「现在往前 `min_silence_duration`」。[`Vad::lead`]、[`Vad::lag`] 照这个算；它自己切出来的段也留着
/// （`segments`），回放结束时拿来核对库挪出来的起止对不对得上。
pub struct Silero {
    vad: VoiceActivityDetector,
    min_silence: usize,
    /// sherpa-onnx 自己切出来的段：开始的采样位置、长度。
    pub segments: Vec<(u64, usize)>,
}

impl Silero {
    /// `min_silence` 是静多久算说完（秒）。
    pub fn new(model: &str, min_silence: f32) -> Result<Silero, String> {
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(model.to_string()),
                threshold: 0.5,
                min_silence_duration: min_silence,
                min_speech_duration: MIN_SPEECH,
                window_size: 512,
                // 同库里一个人声区间的最长（Config::max_talk）。
                max_speech_duration: 30.0,
            },
            sample_rate: 16_000,
            num_threads: 1,
            ..VadModelConfig::default()
        };
        let vad = VoiceActivityDetector::create(&config, 60.0)
            .ok_or("the voice activity model could not be loaded")?;
        Ok(Silero {
            vad,
            min_silence: seconds_to_samples(min_silence),
            segments: Vec::new(),
        })
    }
}

impl Vad for Silero {
    fn accept(&mut self, samples: &[f32]) {
        self.vad.accept_waveform(samples);
        // 段只拿来核对：取出来记下起止就丢掉，免得它在检测器里越攒越多。
        while let Some(segment) = self.vad.front() {
            if self.segments.len() < 100_000 {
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
    /// 算过几次。
    pub calls: usize,
}

impl Speaker {
    pub fn new(model: &str, threads: i32) -> Result<Speaker, String> {
        let config = SpeakerEmbeddingExtractorConfig {
            model: Some(model.to_string()),
            num_threads: threads,
            ..SpeakerEmbeddingExtractorConfig::default()
        };
        let extractor = SpeakerEmbeddingExtractor::create(&config)
            .ok_or("the speaker embedding model could not be loaded")?;
        Ok(Speaker {
            extractor,
            calls: 0,
        })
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

/// SenseVoice 识别（可以不用）。
pub struct Asr {
    recognizer: OfflineRecognizer,
}

impl Asr {
    /// `dir` 里要有 `model.int8.onnx`、`tokens.txt`。
    pub fn new(dir: &str, threads: i32) -> Result<Asr, String> {
        let mut config = OfflineRecognizerConfig::default();
        config.model_config.sense_voice = OfflineSenseVoiceModelConfig {
            model: Some(format!("{dir}/model.int8.onnx")),
            language: Some("auto".to_string()),
            use_itn: true,
        };
        config.model_config.tokens = Some(format!("{dir}/tokens.txt"));
        config.model_config.num_threads = threads;
        let recognizer =
            OfflineRecognizer::create(&config).ok_or("the SenseVoice model could not be loaded")?;
        Ok(Asr { recognizer })
    }

    /// 认一段声音的字。
    pub fn text(&self, samples: &[f32]) -> String {
        let stream = self.recognizer.create_stream();
        stream.accept_waveform(16_000, samples);
        self.recognizer.decode(&stream);
        stream
            .get_result()
            .map(|result| result.text)
            .unwrap_or_default()
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "几秒钟，非负"
)]
pub fn seconds_to_samples(seconds: f32) -> usize {
    (seconds.max(0.0) * RATE as f32).round() as usize
}
