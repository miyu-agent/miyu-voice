//! 总线上的 `stt`（设计 20 第三节「形状」，核心 `docs/reference/bus.md`）：`stt.transcribe`、`stt.record`、`stt.stop`。
//! 模型下好、校验过才登记，选了社区引擎的马上登记（20 第五节、施工 VO-29；67 的 B8 照登记算 ready，头查到 ready 才画麦克风）。配置里选了社区的
//! `stt.engine`（`voice-input.engine` 写那个包的编号）的，转好 16 kHz 的 wav 交给它认，过滤还是这边做。

use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use miyu_ext::{Core, Extension, Method, MethodError};
use serde_json::{Map, Value, json};
use voice_common::audio::{self, Pcm};
use voice_common::blobs;
use voice_common::speaker::Speaker;

use crate::filter;
use crate::recognize::{Heard, LANGUAGES, LONGEST_MS, Refused};
use crate::record::{self, RecordError, Stopper};
use crate::worker::Workers;

/// 三个方法的全名。
pub const METHODS: [&str; 3] = ["stt.transcribe", "stt.record", "stt.stop"];

/// 包的配置（清单里的 `voice-input.*`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// 默认的识别语言。
    pub language: String,
    /// 麦克风的设备名；空的用默认。
    pub microphone: String,
    /// 社区 `stt.engine` 的包编号；空的用自带的 SenseVoice。
    pub engine: String,
    /// 开始听、停止听时响提示音（`voice-input.chime`，出厂开着，施工 VO-25）。
    pub chime: bool,
}

impl Settings {
    /// 照核心交来的配置读。
    #[must_use]
    pub fn from_config(config: &Map<String, Value>) -> Settings {
        let text = |key: &str, default: &str| {
            config
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or(default)
                .trim()
                .to_string()
        };
        Settings {
            language: text("voice-input.language", "zh"),
            microphone: text("voice-input.microphone", ""),
            engine: text("voice-input.engine", ""),
            chime: config
                .get("voice-input.chime")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        }
    }
}

/// 跑着的语音输入。
pub struct Service {
    settings: RwLock<Settings>,
    workers: Workers,
    stopper: Stopper,
    /// 提示音从这放。
    speaker: Speaker,
}

impl Service {
    /// 模型在 `cache`。
    #[must_use]
    pub fn new(cache: PathBuf) -> Arc<Service> {
        Arc::new(Service {
            settings: RwLock::new(Settings::from_config(&Map::new())),
            workers: Workers::new(cache),
            stopper: Stopper::default(),
            speaker: Speaker::default(),
        })
    }

    /// 配置变了：重读。
    pub fn reload(&self, core: &Core) {
        *self
            .settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Settings::from_config(&core.config());
    }

    /// 用自带的 SenseVoice（没选社区引擎）：要模型。
    pub fn own_model(&self) -> bool {
        self.settings().engine.is_empty()
    }

    fn settings(&self) -> Settings {
        self.settings
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// 登记 `stt.*` 三个方法（先不登记，模型下好了 `enable_methods`）和配置页用的 `microphones`、`engines`。
    pub fn register(self: &Arc<Service>, ext: &mut Extension) {
        let service = Arc::clone(self);
        ext.method_with(
            Method::new("stt.transcribe").timeout_ms(120_000).later(),
            move |params, _, core| service.transcribe(params, core),
        );
        let service = Arc::clone(self);
        ext.method_with(
            Method::new("stt.record").timeout_ms(310_000).later(),
            move |params, _, core| service.record(params, core),
        );
        // 配置页麦克风下拉的选项（施工 VO-21）：不上总线、不等模型，装着就答。
        ext.method_with(Method::new("microphones"), move |params, _, core| {
            only(params, &[])?;
            Ok(voice_common::mic::choices(&core.language()))
        });
        // 配置页「引擎」下拉的选项（施工 VO-29）：头一项是空值「本机的 SenseVoice」，后面是装着的、接进 stt.engine 的包。
        ext.method_with(Method::new("engines"), move |params, _, core| {
            only(params, &[])?;
            let language = core.language();
            let own = match language.as_str() {
                "zh" => "本机的 SenseVoice",
                "ja" => "このコンピューターの SenseVoice",
                _ => "SenseVoice on this computer",
            };
            let mut choices = vec![json!({"value": "", "name": own})];
            choices.extend(
                voice_common::plugs::listed(core, "stt.engine")
                    .iter()
                    .map(|plugged| voice_common::plugs::choice(plugged, &language)),
            );
            Ok(json!({"choices": choices}))
        });
        let service = Arc::clone(self);
        ext.method_with(
            Method::new("stt.stop").timeout_ms(5_000).later(),
            move |params, _, _| {
                only(params, &[])?;
                Ok(json!({"stopped": service.stopper.stop()}))
            },
        );
    }

    fn transcribe(&self, params: &Value, core: &Core) -> Result<Value, MethodError> {
        only(params, &["audio", "language"])?;
        let blob = params["audio"].as_str().ok_or_else(|| bad("Give audio."))?;
        let bytes = blobs::get(core, blob).map_err(|why| MethodError::new("bad_audio", why))?;
        let language = self.language(params)?;
        // 自带的引擎：wav 原样交给识别子进程，主进程不解码（子进程解不了的照 bad_audio 回）。
        if self.settings().engine.is_empty() {
            if let Err(why) = audio::check_wav(&bytes) {
                return Err(MethodError::new("bad_audio", why.0));
            }
            if audio::wav_silent(&bytes).map_err(|why| MethodError::new("bad_audio", why.0))? {
                return Err(silent_audio());
            }
            if !audio::wav_heard_speech(&bytes)
                .map_err(|why| MethodError::new("bad_audio", why.0))?
            {
                let duration_ms = audio::wav_duration_ms(&bytes)
                    .map_err(|why| MethodError::new("bad_audio", why.0))?;
                return Ok(nothing_heard(&language, duration_ms, None, None));
            }
            let heard = self
                .workers
                .transcribe_wav(&bytes, &language)
                .map_err(refused)?;
            return Ok(answer(&heard, None));
        }
        let pcm = community_pcm(&bytes)?;
        if audio::silent(&pcm.samples) {
            return Err(silent_audio());
        }
        if !audio::heard_speech(&pcm.samples, pcm.rate) {
            return Ok(nothing_heard(&language, pcm.duration_ms(), None, None));
        }
        Ok(answer(&self.recognize(core, &pcm, &language)?, None))
    }

    fn record(&self, params: &Value, core: &Core) -> Result<Value, MethodError> {
        only(params, &["language", "max_ms", "silence_ms"])?;
        let language = self.language(params)?;
        let max_ms = number(params, "max_ms", 60_000, 1_000, 300_000)?;
        let silence_ms = number(params, "silence_ms", 1_200, 300, 5_000)?;
        let settings = self.settings();
        let microphone = Some(settings.microphone.as_str()).filter(|name| !name.is_empty());
        let (pcm, ended, device) = record::record(
            microphone,
            silence_ms,
            max_ms,
            &self.stopper,
            settings.chime.then_some(&self.speaker),
        )
        .map_err(|error| match error {
            RecordError::MicBusy => {
                MethodError::new("mic_busy", "Another dictation is using the microphone.")
            }
            RecordError::NoMicrophone(why) => MethodError::new("no_microphone", why),
        })?;
        // 开始听以前就叫停了（审计 #120）：什么都没录，照没听清回，不是麦克风没声音。
        if pcm.samples.is_empty() {
            return Ok(
                json!({"text": "", "language": language, "duration_ms": 0, "clear": false,
                             "ended": ended.as_str()}),
            );
        }
        if audio::silent(&pcm.samples) {
            return Err(silent_audio());
        }
        if !audio::heard_speech(&pcm.samples, pcm.rate) {
            return Ok(nothing_heard(
                &language,
                pcm.duration_ms(),
                Some(&device),
                Some(ended.as_str()),
            ));
        }
        Ok(answer(
            &self.recognize(core, &pcm, &language)?,
            Some(ended.as_str()),
        ))
    }

    /// 认：自带的交识别子进程；选了社区引擎的交给它，过滤照样这边做。
    fn recognize(&self, core: &Core, pcm: &Pcm, language: &str) -> Result<Heard, MethodError> {
        let engine = self.settings().engine;
        if engine.is_empty() {
            return self.workers.transcribe(pcm, language).map_err(refused);
        }
        let duration_ms = pcm.duration_ms();
        within_limit(duration_ms)?;
        if !filter::long_enough(duration_ms) {
            return Ok(Heard {
                text: String::new(),
                language: language.to_string(),
                duration_ms,
                clear: false,
            });
        }
        let samples = crate::recognize::resampled(pcm).map_err(refused)?;
        let wav = audio::write_wav(&samples, crate::recognize::RATE);
        let blob = blobs::put(core, &wav, "speech.wav", "audio/wav")
            .map_err(|error| MethodError::new("engine_failed", error.to_string()))?;
        let answer = core
            .call(
                "bus.call",
                json!({"name": "stt.engine", "package": engine, "method": "transcribe",
                       "params": {"audio": blob, "language": language}}),
            )
            .map_err(|error| engine_failed(&engine, &error))?;
        let text = filter::kept(answer["text"].as_str().unwrap_or_default());
        Ok(Heard {
            clear: text.is_some(),
            text: text.unwrap_or_default(),
            language: language.to_string(),
            duration_ms,
        })
    }

    fn language(&self, params: &Value) -> Result<String, MethodError> {
        let language = params["language"]
            .as_str()
            .map_or_else(|| self.settings().language, str::to_string);
        if LANGUAGES.contains(&language.as_str()) {
            Ok(language)
        } else {
            Err(bad(&format!("Unknown language {language}.")))
        }
    }
}

fn answer(heard: &Heard, ended: Option<&str>) -> Value {
    let mut answer = json!({
        "text": heard.text,
        "language": heard.language,
        "duration_ms": heard.duration_ms,
        "clear": heard.clear,
    });
    if let Some(ended) = ended {
        answer["ended"] = ended.into();
    }
    answer
}

/// 没听到说话（施工 VO-33，`voice_common::audio::QUIET_RMS`）：不送去认（也不花社区引擎的钱），照「没听清」回，多 `speech: false`；
/// 录本机麦克风的再带 `device`（开的是哪个，给人看的名字），头照它说「没听到说话，看看麦克风选对没有，现在用的是 …」。
/// 不当出错：认得的头照旧说「没听清」。
fn nothing_heard(
    language: &str,
    duration_ms: u64,
    device: Option<&str>,
    ended: Option<&str>,
) -> Value {
    let mut answer = json!({
        "text": "",
        "language": language,
        "duration_ms": duration_ms,
        "clear": false,
        "speech": false,
    });
    if let Some(device) = device.filter(|device| !device.is_empty()) {
        answer["device"] = device.into();
    }
    if let Some(ended) = ended {
        answer["ended"] = ended.into();
    }
    answer
}

/// 社区引擎认不了：写明是哪个包，原因照它自己说的（[`voice_common::refusal::why`]；原来只剩核心那句「方法执行失败。」，
/// 项目主人 2026-11-20 验收第 6 条，施工 VO-45）。引擎回 `quota`（余额或额度用完）的原样交 `quota`，不包成 `engine_failed`
/// （核心 `bus.md` 的 `stt.engine`，施工 VL-1）。
fn engine_failed(engine: &str, error: &miyu_ext::CoreError) -> MethodError {
    let code = if voice_common::refusal::quota(error) {
        "quota"
    } else {
        "engine_failed"
    };
    MethodError::new(
        code,
        format!("{engine}: {}", voice_common::refusal::why(error)),
    )
}

/// 交社区引擎的 wav 解成样本（审计 #122）：先照头算时长，超了 [`LONGEST_MS`] 的回 `too_long`，不在常驻的主进程里整段解码。
fn community_pcm(bytes: &[u8]) -> Result<Pcm, MethodError> {
    let duration_ms =
        audio::wav_duration_ms(bytes).map_err(|why| MethodError::new("bad_audio", why.0))?;
    within_limit(duration_ms)?;
    audio::read_wav(bytes).map_err(|why| MethodError::new("bad_audio", why.0))
}

/// 社区引擎那一路的时长上限，和自带的识别一样（审计 #122）。
fn within_limit(duration_ms: u64) -> Result<(), MethodError> {
    if duration_ms > LONGEST_MS {
        return Err(refused(Refused::TooLong));
    }
    Ok(())
}

/// 整段是数字静音（施工 VO-26，核心 `reference/bus.md` 的 `silent_audio`）：多半是麦克风那头没声音，不是没说话。
fn silent_audio() -> MethodError {
    MethodError::new(
        "silent_audio",
        "The recording is digital silence: the microphone is muted, unplugged, or the system's default input carries no sound.",
    )
}

fn refused(refused: Refused) -> MethodError {
    match refused {
        Refused::TooLong => MethodError::new("too_long", "The audio is longer than 10 minutes."),
        Refused::Language(language) => bad(&format!("Unknown language {language}.")),
        Refused::Engine(why) => MethodError::new("engine_failed", why),
    }
}

/// 一个整数参数：没写用 `default`，要在 `min` 到 `max` 之间。
fn number(params: &Value, key: &str, default: u64, min: u64, max: u64) -> Result<u64, MethodError> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(value) => value
            .as_u64()
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| bad(&format!("{key} must be {min} to {max}."))),
    }
}

/// 参数里只能有这几格（不认识的报 `bad_params`）。
fn only(params: &Value, allowed: &[&str]) -> Result<(), MethodError> {
    let Some(fields) = params.as_object() else {
        return Ok(());
    };
    match fields.keys().find(|key| !allowed.contains(&key.as_str())) {
        Some(unknown) => Err(bad(&format!("Unknown field {unknown}."))),
        None => Ok(()),
    }
}

fn bad(message: &str) -> MethodError {
    MethodError::new("bad_params", message)
}

#[cfg(test)]
mod tests;
