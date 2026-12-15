//! 回放工具的参数。

use voice_hear::{Config, RATE};

pub struct Options {
    pub wav: String,
    pub vad: String,
    pub spk: String,
    pub enroll: Vec<(String, f64, f64)>,
    pub asr: Option<String>,
    pub out: Option<String>,
    pub vad_silence: f32,
    pub threads: i32,
    pub config: Config,
    pub sets: Vec<String>,
    /// 「对谁说」那一种输出写到哪里；不写就不出这一种。
    pub floor: Option<String>,
    /// AI 的名字（可以写多个，可以不写）：按识别出来的文字兜底找有没有叫到。
    pub names: Vec<String>,
    /// 第二个人声检测器静多久算停了一下（秒）；`None` 是不要第二个检测器。
    pub pause: Option<f32>,
    /// 先单独量两个人声检测器各要多少处理时间。
    pub time_vad: bool,
}

pub fn parse(args: Vec<String>) -> Result<Options, String> {
    let mut options = Options {
        wav: String::new(),
        vad: String::new(),
        spk: String::new(),
        enroll: Vec::new(),
        asr: None,
        out: None,
        vad_silence: 0.6,
        threads: 2,
        config: Config::default(),
        sets: Vec::new(),
        floor: None,
        names: Vec::new(),
        pause: Some(voice_hear::sherpa::PAUSE),
        time_vad: false,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--vad" => options.vad = value()?,
            "--spk" => options.spk = value()?,
            "--asr" => options.asr = Some(value()?),
            "--out" => options.out = Some(value()?),
            "--floor" => options.floor = Some(value()?),
            "--name" => options.names.push(value()?),
            "--vad-silence" => options.vad_silence = number(&value()?)?,
            "--pause" => {
                let value = value()?;
                options.pause = if value == "off" {
                    None
                } else {
                    Some(number(&value)?)
                };
            }
            "--time-vad" => options.time_vad = true,
            "--threads" => {
                options.threads = value()?.parse().map_err(|_| "bad --threads".to_string())?;
            }
            "--enroll" => {
                let spec = value()?;
                let (name, range) = spec
                    .rsplit_once('=')
                    .ok_or("--enroll wants <name>=<from>-<to>")?;
                let (from, to) = range
                    .split_once('-')
                    .ok_or("--enroll wants <name>=<from>-<to>")?;
                let parse = |text: &str| {
                    text.parse::<f64>()
                        .map_err(|_| format!("bad time in --enroll {spec}"))
                };
                options
                    .enroll
                    .push((name.to_string(), parse(from)?, parse(to)?));
            }
            "--set" => {
                let spec = value()?;
                set(&mut options.config, &spec)?;
                options.sets.push(spec);
            }
            _ if options.wav.is_empty() && !arg.starts_with("--") => options.wav = arg,
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    if options.wav.is_empty() || options.vad.is_empty() || options.spk.is_empty() {
        return Err("usage: replay <file.wav> --vad <silero_vad.onnx> --spk <speaker.onnx> [--enroll name=from-to]...".to_string());
    }
    Ok(options)
}

/// `--set 配置项=值`：相似度直接写，长度写秒。
fn set(config: &mut Config, spec: &str) -> Result<(), String> {
    let (key, value) = spec
        .split_once('=')
        .ok_or_else(|| format!("--set wants <key>=<value>, got {spec}"))?;
    let value = number(value)?;
    let length = seconds_to_samples(value);
    match key {
        "sure" => config.sure = value,
        "margin" => config.margin = value,
        "maybe" => config.maybe = value,
        "window" => config.window = length,
        "step" => config.step = length,
        "cut_search" => config.cut_search = length,
        "onset" => config.onset = length,
        "too_short" => config.too_short = length,
        "follow_gap" => config.follow_gap = length,
        "new_speaker" => config.new_speaker = length,
        "learn" => config.learn = length,
        "max_talk" => config.max_talk = length,
        "embed_max" => config.embed_max = length,
        _ => return Err(format!("unknown config key {key}")),
    }
    Ok(())
}

fn number(text: &str) -> Result<f32, String> {
    text.parse().map_err(|_| format!("not a number: {text}"))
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
