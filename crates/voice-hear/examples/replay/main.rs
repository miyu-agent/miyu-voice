//! 离线回放（施工 LV-1）：读一个 16 kHz 单声道的 wav，按 20 毫秒一块喂给 `voice-hear`，把事件写成一行一条的 JSON。
//!
//! ```text
//! replay <录音.wav> --vad <silero_vad.onnx> --spk <声纹模型.onnx>
//!        [--enroll <名字>=<起>-<止>]...   同一个名字写几次就把几段拼起来登记（秒）
//!        [--asr <SenseVoice 模型目录>]    写了就把每个片段识别成文字
//!        [--out <输出.jsonl>]            不写就写到标准输出
//!        [--vad-silence <秒>]            人声检测静多久算说完，默认 0.6
//!        [--threads <n>]                 声纹提取、识别各用几个线程，默认 2
//!        [--set <配置项>=<值>]...         改库的配置（试参数用）：sure、margin、maybe 是相似度，其余是秒
//! ```
//!
//! 结束时在标准错误上打印：声音总长、处理用时、每个片段从「这段话结束」到「事件发出」隔了多久（按声音的时间算，中位数
//! 和最大值）、常驻内存的最高值。

mod backend;
mod wav;

use std::io::Write;
use std::time::Instant;

use serde_json::json;
use voice_hear::{Confidence, Config, Event, Hearer, RATE, Roster};

use backend::{Asr, Silero, Speaker, seconds_to_samples};

/// 一次喂多少个采样：20 毫秒。
const CHUNK: usize = RATE / 50;

struct Options {
    wav: String,
    vad: String,
    spk: String,
    enroll: Vec<(String, f64, f64)>,
    asr: Option<String>,
    out: Option<String>,
    vad_silence: f32,
    threads: i32,
    config: Config,
    sets: Vec<String>,
}

fn main() {
    if let Err(error) = run() {
        eprintln!("replay: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let options = parse(std::env::args().skip(1).collect())?;
    let bytes = std::fs::read(&options.wav).map_err(|error| format!("{}: {error}", options.wav))?;
    let audio = wav::read(&bytes)?;
    drop(bytes);
    let vad = Silero::new(&options.vad, options.vad_silence)?;
    let mut speaker = Speaker::new(&options.spk, options.threads)?;
    let asr = options
        .asr
        .as_deref()
        .map(|dir| Asr::new(dir, options.threads))
        .transpose()?;
    let roster = enroll(&options, &audio, &mut speaker)?;
    let mut hearer = Hearer::new(vad, speaker, options.config.clone(), roster);
    let mut out: Box<dyn Write> = match &options.out {
        Some(path) => Box::new(std::io::BufWriter::new(
            std::fs::File::create(path).map_err(|error| format!("{path}: {error}"))?,
        )),
        None => Box::new(std::io::stdout().lock()),
    };
    let mut latencies: Vec<u64> = Vec::new();
    let mut marks: Vec<(bool, u64)> = Vec::new();
    let mut hearing = std::time::Duration::ZERO;
    let mut recognizing = std::time::Duration::ZERO;
    let mut pieces = 0_usize;
    let chunks: Vec<&[f32]> = audio.chunks(CHUNK).collect();
    for index in 0..=chunks.len() {
        let began = Instant::now();
        let events = match chunks.get(index) {
            Some(chunk) => hearer.feed(chunk),
            None => hearer.finish(),
        };
        hearing += began.elapsed();
        let now = hearer.position();
        for event in events {
            let line = match event {
                Event::Onset { at } => {
                    marks.push((true, at));
                    json!({"event": "onset", "at": seconds(at)})
                }
                Event::Quiet { at } => {
                    marks.push((false, at));
                    json!({"event": "quiet", "at": seconds(at)})
                }
                Event::Piece(piece) => {
                    pieces += 1;
                    latencies.push(now.saturating_sub(piece.end));
                    let began = Instant::now();
                    let text = asr.as_ref().map(|asr| asr.text(&piece.audio));
                    recognizing += began.elapsed();
                    json!({
                        "event": "piece",
                        "start": seconds(piece.start),
                        "end": seconds(piece.end),
                        "speaker": piece.speaker.as_ref().map(ToString::to_string),
                        "confidence": match piece.confidence {
                            Confidence::Sure => "sure",
                            Confidence::Likely => "likely",
                            Confidence::Unsure => "unsure",
                        },
                        "similarity": piece.similarity,
                        "runner_up": piece.runner_up,
                        "new": piece.new_speaker,
                        "emitted": seconds(now),
                        "text": text,
                    })
                }
            };
            writeln!(out, "{line}").map_err(|error| error.to_string())?;
        }
    }
    out.flush().map_err(|error| error.to_string())?;
    latencies.sort_unstable();
    let median = latencies.get(latencies.len() / 2).copied().unwrap_or(0);
    let worst = latencies.last().copied().unwrap_or(0);
    let total = seconds(u64::try_from(audio.len()).unwrap_or(0));
    eprintln!(
        "audio: {total:.1} s, pieces: {pieces}, people: {}",
        hearer.roster().len()
    );
    eprintln!(
        "hearing took {:.1} s ({:.3}x real time), recognizing took {:.1} s",
        hearing.as_secs_f64(),
        hearing.as_secs_f64() / total,
        recognizing.as_secs_f64()
    );
    eprintln!(
        "piece end -> event: median {:.2} s, max {:.2} s (audio time)",
        seconds(median),
        seconds(worst)
    );
    eprintln!(
        "peak resident memory: {}",
        peak_rss().unwrap_or_else(|| "unknown".to_string())
    );
    eprintln!(
        "config: {:?}; vad-silence {} s; sets {:?}",
        options.config, options.vad_silence, options.sets
    );
    check_edges(&marks, &hearer.vad().segments);
    Ok(())
}

/// 核对库按 `lead`、`lag` 挪出来的区间起止和 sherpa-onnx 自己切的段对不对得上：每个开口、结束找最近的段头、段尾。
fn check_edges(marks: &[(bool, u64)], segments: &[(u64, usize)]) {
    for (onset, what) in [
        (true, "onset vs segment start"),
        (false, "quiet vs segment end"),
    ] {
        let mut gaps: Vec<u64> = marks
            .iter()
            .filter(|(is_onset, _)| *is_onset == onset)
            .filter_map(|(_, at)| {
                segments
                    .iter()
                    .map(|(start, length)| {
                        if onset {
                            *start
                        } else {
                            start + u64::try_from(*length).unwrap_or(0)
                        }
                    })
                    .map(|edge| edge.abs_diff(*at))
                    .min()
            })
            .collect();
        gaps.sort_unstable();
        let median = gaps.get(gaps.len() / 2).copied().unwrap_or(0);
        let worst = gaps.last().copied().unwrap_or(0);
        eprintln!(
            "{what}: {} marks, {} segments, median gap {:.3} s, max {:.3} s",
            gaps.len(),
            segments.len(),
            seconds(median),
            seconds(worst)
        );
    }
}

/// 照 `--enroll` 登记：同一个名字的几段拼起来算一个声纹。
fn enroll(options: &Options, audio: &[f32], speaker: &mut Speaker) -> Result<Roster, String> {
    use voice_hear::Embedder;
    let mut names: Vec<&str> = Vec::new();
    for (name, _, _) in &options.enroll {
        if !names.contains(&name.as_str()) {
            names.push(name);
        }
    }
    let mut roster = Roster::new();
    for name in names {
        let mut joined = Vec::new();
        for (_, from, to) in options.enroll.iter().filter(|(who, _, _)| who == name) {
            let from = seconds_to_samples_f64(*from).min(audio.len());
            let to = seconds_to_samples_f64(*to).clamp(from, audio.len());
            joined.extend_from_slice(&audio[from..to]);
        }
        let voice = speaker
            .embed(&joined)
            .ok_or_else(|| format!("could not embed the enrollment audio of {name}"))?;
        if !roster.enroll(name, &voice) {
            return Err(format!("the enrollment voice of {name} is empty"));
        }
        eprintln!(
            "enrolled {name}: {:.1} s of audio",
            seconds(u64::try_from(joined.len()).unwrap_or(0))
        );
    }
    Ok(roster)
}

fn parse(args: Vec<String>) -> Result<Options, String> {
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
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--vad" => options.vad = value()?,
            "--spk" => options.spk = value()?,
            "--asr" => options.asr = Some(value()?),
            "--out" => options.out = Some(value()?),
            "--vad-silence" => options.vad_silence = number(&value()?)?,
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

#[expect(clippy::cast_precision_loss, reason = "录音的长度换成秒")]
fn seconds(position: u64) -> f64 {
    position as f64 / RATE as f64
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "录音里的时间，非负"
)]
fn seconds_to_samples_f64(seconds: f64) -> usize {
    (seconds.max(0.0) * RATE as f64).round() as usize
}

/// 常驻内存的最高值（Linux 的 VmHWM）；别的系统交回 `None`。
fn peak_rss() -> Option<String> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    Some(line.trim_start_matches("VmHWM:").trim().to_string())
}
