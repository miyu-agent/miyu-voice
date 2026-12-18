//! 引擎要的认字、合成、嘴的真实现（施工 LV-5 第二节丁）。认字、合成只照总线上的名字调（`stt`、`tts`），不写包名
//! （仓库规矩第 3 条）。
//!
//! | 引擎要的 | 真的实现 |
//! |---|---|
//! | 认字 | 声音写成 16 kHz 单声道 wav，存成 blob，调 `stt.transcribe` |
//! | 合成 | 调 `tts.synthesize`（要 wav，带上会话的人格），取回 blob |
//! | 嘴 | `voice_common::speaker`，用 LV-4 加的调音量、报播到哪里 |

use std::sync::Arc;

use miyu_ext::Core;
use serde_json::json;
use voice_common::speaker::{PlayError, Speaker};
use voice_common::{audio, blobs};
use voice_engine::{Clip, Mouth, Played, Recognizer, Synthesizer, Transcript};
use voice_hear::RATE;

use crate::host::desk::{Hitch, Shared};

/// 认字：总线上的 `stt`；被拒、没把握的另告诉 `shared` 里的 [`Hitch`] 那一头（施工 LV-55）。
pub struct Stt(pub Core, pub Arc<Shared>);

impl Recognizer for Stt {
    fn transcribe(&mut self, samples: &[f32]) -> Result<Transcript, String> {
        let wav = audio::write_wav(samples, u32::try_from(RATE).unwrap_or(16_000));
        let blob = blobs::put(&self.0, &wav, "heard.wav", "audio/wav")
            .map_err(|error| format!("blob.put: {error}"))?;
        let answer = self.0.call(
            "bus.call",
            json!({"name": "stt", "method": "transcribe", "params": {"audio": blob}}),
        );
        let answer = match answer {
            Ok(answer) => answer,
            Err(error) => {
                let why = format!("stt.transcribe: {error}");
                hitch(&self.1, Hitch::Recognition(error));
                return Err(why);
            }
        };
        let clear = answer["clear"] == true;
        if !clear {
            hitch(&self.1, Hitch::Unclear);
        }
        Ok(Transcript {
            text: answer["text"].as_str().unwrap_or_default().to_string(),
            clear,
        })
    }
}

/// 告诉 [`Hitch`] 那一头（没有的不管）。
fn hitch(shared: &Shared, what: Hitch) {
    if let Some(hitch) = shared.hitch.get() {
        hitch(what);
    }
}

/// 合成：总线上的 `tts`，带上会话的人格（照它挑音色）。
pub struct Tts {
    /// 连着的核心。
    pub core: Core,
    /// 会话的人格从这里读（开会话时记下的）。
    pub shared: Arc<Shared>,
}

impl Synthesizer for Tts {
    fn synthesize(&mut self, text: &str) -> Result<Clip, String> {
        let persona = self
            .shared
            .persona
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let answer = self
            .core
            .call(
                "bus.call",
                json!({"name": "tts", "method": "synthesize",
                       "params": {"text": text, "persona": persona, "format": "wav"}}),
            )
            .map_err(|error| {
                let why = format!("tts.synthesize: {error}");
                hitch(&self.shared, Hitch::Speech(error));
                why
            })?;
        let blob = answer["audio"]
            .as_str()
            .ok_or_else(|| format!("tts.synthesize gave no audio: {answer}"))?;
        let bytes = blobs::get(&self.core, blob)?;
        let duration = audio::wav_duration_ms(&bytes).map_err(|why| why.0)?;
        Ok(Clip {
            audio: bytes,
            duration,
        })
    }
}

/// 取回会话里工具结果交出的一段语音（施工 LV-12：`blob.get` 带 `session`），用音箱放的同一个解码器量时长（读不出来的
/// 就是放不出来的）。错误交回原因码和说明：`no_blob`（取不回）、`bad_audio`（解不了：只认 mp3、wav）、`empty_audio`。
///
/// # Errors
///
/// 见上。
pub fn fetch_voice(core: &Core, session: &str, blob: &str) -> Result<Clip, (&'static str, String)> {
    let bytes = blobs::get_in(core, blob, Some(session)).map_err(|why| ("no_blob", why))?;
    let duration = voice_common::speaker::duration_ms(&bytes).map_err(|error| match error {
        PlayError::BadAudio(why) | PlayError::NoSpeaker(why) => ("bad_audio", why),
    })?;
    if duration == 0 {
        return Err(("empty_audio", "The audio is empty.".to_string()));
    }
    Ok(Clip {
        audio: bytes,
        duration,
    })
}

/// 嘴：本机的音箱。
pub struct SpeakerMouth(pub Speaker);

impl Mouth for SpeakerMouth {
    fn play(&self, clip: &Clip) -> Played {
        match self.0.play(clip.audio.clone()) {
            Ok(true) => Played::Finished,
            Ok(false) => Played::Stopped,
            Err(PlayError::BadAudio(why) | PlayError::NoSpeaker(why)) => Played::Failed(why),
        }
    }

    fn set_volume(&self, volume: f32) {
        self.0.set_volume(volume);
    }

    fn stop(&self) {
        self.0.stop();
    }

    fn position(&self) -> Option<u64> {
        self.0.position()
    }
}

/// 「念得出来」的转换：`voice_common::speakable`，转完是空的没有可念的。对话引擎一句一句交来，只有链接的一句（施工 LV-63，
/// `voice_common::speakable::only_links`：回答末尾另起几行列的来源）也没有可念的，同括号里的旁白一样不合成、不上字幕。
#[must_use]
pub fn speakable(text: &str) -> Option<String> {
    if voice_common::speakable::only_links(text) {
        return None;
    }
    let speech = voice_common::speakable::to_speech(text);
    (!speech.trim().is_empty()).then_some(speech)
}

#[cfg(test)]
mod tests;
