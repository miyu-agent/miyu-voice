//! SenseVoice 识别：只在回放工具里用。人声检测和声纹提取的真后端在库里（`voice_hear::sherpa`，特性 `sherpa`）。

use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineSenseVoiceModelConfig};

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
