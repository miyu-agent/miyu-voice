//! 离线回放（施工 LV-1、LV-2）：读一个 16 kHz 单声道的 wav，按 20 毫秒一块喂给 `voice-hear`，把事件写成一行一条的 JSON。
//! 要开 `voice-hear` 的特性 `sherpa` 才编（真的人声检测、声纹提取在库里）。
//!
//! ```text
//! replay <录音.wav> --vad <silero_vad.onnx> --spk <声纹模型.onnx>
//!        [--enroll <名字>=<起>-<止>]...   同一个名字写几次就把几段拼起来登记（秒）
//!        [--asr <SenseVoice 模型目录>]    写了就把每个片段识别成文字
//!        [--out <输出.jsonl>]            不写就写到标准输出
//!        [--vad-silence <秒>]            人声检测静多久算说完，默认 0.6
//!        [--pause <秒>|off]              第二个人声检测器静多久算停了一下，默认 0.2（施工 LV-6）；off 是不要它
//!        [--time-vad]                    先单独量两个人声检测器处理整段声音各用多少秒
//!        [--threads <n>]                 声纹提取、识别各用几个线程，默认 2
//!        [--set <配置项>=<值>]...         改库的配置（试参数用）：sure、margin、maybe 是相似度，其余是秒
//!        [--floor <输出.jsonl>]          另写一种输出：片段、文字、对谁说的判断连在一起，一行一条
//!        [--name <AI 的名字>]...          AI 的名字，可以写多个、可以不写；按识别出来的文字兜底找有没有叫到
//! ```
//!
//! 结束时在标准错误上打印：声音总长、处理用时、每个片段从「这段话结束」到「事件发出」隔了多久（按声音的时间算，中位数
//! 和最大值）、常驻内存的最高值；施工 LV-6 的停顿表（`pauses.rs`）。

mod args;
mod backend;
mod floor;
mod pauses;
mod wav;

use std::io::Write;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use voice_hear::sherpa::{Silero, Speaker};
use voice_hear::{Confidence, Event, Hearer, Piece, RATE, Roster};

use args::{Options, parse};
use backend::Asr;
use floor::Floor;
use pauses::Pauses;

/// 一次喂多少个采样：20 毫秒。
const CHUNK: usize = RATE / 50;
/// 回放结束时核对起止用：人声检测自己切的段最多留这么多。
const SEGMENTS_KEPT: usize = 100_000;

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
    if options.time_vad {
        time_vad(&options, &audio)?;
    }
    let mut vad = Silero::with_pause(&options.vad, options.vad_silence, options.pause)
        .map_err(|error| error.to_string())?;
    vad.record_segments(SEGMENTS_KEPT);
    let mut speaker =
        Speaker::new(&options.spk, options.threads).map_err(|error| error.to_string())?;
    let asr = options
        .asr
        .as_deref()
        .map(|dir| Asr::new(dir, options.threads))
        .transpose()?;
    let roster = enroll(&options, &audio, &mut speaker)?;
    let mut hearer = Hearer::new(vad, speaker, options.config.clone(), roster);
    let mut out = create(options.out.as_deref())?;
    let mut floor = match &options.floor {
        Some(path) => Some(Floor::new(options.names.clone(), create(Some(path))?)),
        None => None,
    };
    let mut stats = Stats::default();
    let chunks: Vec<&[f32]> = audio.chunks(CHUNK).collect();
    for index in 0..=chunks.len() {
        let began = Instant::now();
        let events = match chunks.get(index) {
            Some(chunk) => hearer.feed(chunk),
            None => hearer.finish(),
        };
        stats.hearing += began.elapsed();
        let now = hearer.position();
        for event in events {
            stats.pauses.event(now, &event);
            let line = match event {
                Event::Onset { at } => {
                    stats.marks.push((true, at));
                    json!({"event": "onset", "at": seconds(at), "emitted": seconds(now)})
                }
                Event::Quiet { at } => {
                    stats.marks.push((false, at));
                    json!({"event": "quiet", "at": seconds(at), "emitted": seconds(now)})
                }
                Event::Pause { at } => {
                    json!({"event": "pause", "at": seconds(at), "emitted": seconds(now)})
                }
                Event::Resume { at } => {
                    json!({"event": "resume", "at": seconds(at), "emitted": seconds(now)})
                }
                Event::Piece(piece) => {
                    stats.pieces += 1;
                    stats.tails += usize::from(piece.tail);
                    stats.latencies.push(now.saturating_sub(piece.end));
                    let began = Instant::now();
                    let text = asr.as_ref().map(|asr| asr.text(&piece.audio));
                    stats.recognizing += began.elapsed();
                    if let Some(floor) = &mut floor {
                        floor.piece(&piece, text.as_deref())?;
                    }
                    piece_line(&piece, now, text.as_deref())
                }
            };
            writeln!(out, "{line}").map_err(|error| error.to_string())?;
        }
    }
    out.flush().map_err(|error| error.to_string())?;
    if let Some(floor) = &mut floor {
        floor.flush()?;
    }
    report(&options, &mut stats, audio.len(), &hearer);
    Ok(())
}

/// 回放时攒的统计。
#[derive(Default)]
struct Stats {
    latencies: Vec<u64>,
    marks: Vec<(bool, u64)>,
    hearing: Duration,
    recognizing: Duration,
    pieces: usize,
    tails: usize,
    pauses: Pauses,
}

/// 打开输出：有路径写文件，没有写标准输出。
fn create(path: Option<&str>) -> Result<Box<dyn Write>, String> {
    Ok(match path {
        Some(path) => Box::new(std::io::BufWriter::new(
            std::fs::File::create(path).map_err(|error| format!("{path}: {error}"))?,
        )),
        None => Box::new(std::io::stdout().lock()),
    })
}

/// 一个片段写成一行。
fn piece_line(piece: &Piece, now: u64, text: Option<&str>) -> Value {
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
        "tail": piece.tail,
        "emitted": seconds(now),
        "text": text,
    })
}

/// 结束时在标准错误上打印统计。
fn report(options: &Options, stats: &mut Stats, samples: usize, hearer: &Hearer<Silero, Speaker>) {
    stats.latencies.sort_unstable();
    let median = stats
        .latencies
        .get(stats.latencies.len() / 2)
        .copied()
        .unwrap_or(0);
    let worst = stats.latencies.last().copied().unwrap_or(0);
    let total = seconds(u64::try_from(samples).unwrap_or(0));
    eprintln!(
        "audio: {total:.1} s, pieces: {}, people: {}",
        stats.pieces,
        hearer.roster().len()
    );
    eprintln!(
        "hearing took {:.1} s ({:.3}x real time), recognizing took {:.1} s",
        stats.hearing.as_secs_f64(),
        stats.hearing.as_secs_f64() / total,
        stats.recognizing.as_secs_f64()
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
    eprintln!("tail cuts: {}", stats.tails);
    check_edges(&stats.marks, hearer.vad().segments());
    let label = options
        .pause
        .map_or_else(|| "off".to_string(), |pause| format!("{pause} s"));
    stats.pauses.report(&label, hearer.vad().pause_segments());
}

/// 两个人声检测器各自处理整段声音用多少秒：只有第一个的，和两个都有的（按 512 个采样一块交，同库里的交法）。
fn time_vad(options: &Options, audio: &[f32]) -> Result<(), String> {
    use voice_hear::Vad;
    let mut took = Vec::new();
    for pause in [None, options.pause] {
        let mut vad = Silero::with_pause(&options.vad, options.vad_silence, pause)
            .map_err(|error| error.to_string())?;
        let began = Instant::now();
        for block in audio.chunks(512) {
            vad.accept(block);
        }
        took.push(began.elapsed().as_secs_f64());
    }
    eprintln!(
        "voice activity only: one detector {:.2} s, with the second ({:?} s) {:.2} s, extra {:.2} s",
        took[0],
        options.pause,
        took[1],
        took[1] - took[0]
    );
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
