//! 收音（施工 LV-5 第二节丁）：`voice_common::mic` 开麦，重采样到 16 kHz，一块块交给引擎的耳朵；整机的麦克风锁照听写的拿法
//! 拿（`MicLock::for_dictation`：立「想要」的记号，语音助手看到就让出来）。拿不到的过一会儿再试，设备出错的关了重开。
//!
//! 测试用的「麦克风」：设了 `MIYU_TALK_TEST_MIC=<wav>` 就不开真的麦克风、不碰麦克风锁，照真实的速度喂这个文件，放完以后
//! 一直喂静音。文件必须是 16 kHz 单声道（照 wav 头查），不是的话报错退出，不悄悄地喂。
//!
//! 登记声纹要从麦克风录的（`miyu talk enroll` 不写 `--wav`），收到的声音同时抄一份进 [`Tap`]。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use sherpa_onnx::LinearResampler;
use voice_common::mic::Mic;
use voice_common::mic_lock::{LockError, MicLock};
use voice_engine::Handle;
use voice_hear::RATE;

/// 测试用的麦克风文件。
pub const TEST_MIC: &str = "MIYU_TALK_TEST_MIC";
/// 一块多少个采样（16 kHz 下 32 毫秒）。
pub const BLOCK: usize = 512;
/// 拿不到麦克风时隔多久再试。
const RETRY: Duration = Duration::from_secs(1);

/// 抄一份收到的声音（登记声纹用）：`Some` 的时候往里加，最多 [`TAP_MAX`] 个采样。
pub type Tap = Arc<Mutex<Option<Vec<f32>>>>;
/// 抄的最多多少个采样：16 kHz 的 10 秒。
pub const TAP_MAX: usize = RATE * 10;

/// 收到的一块：交给引擎，抄一份。
fn deliver(handle: &Handle, tap: &Tap, block: Vec<f32>) {
    if let Some(copy) = tap.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        let room = TAP_MAX.saturating_sub(copy.len());
        copy.extend(block.iter().take(room));
    }
    handle.hear(block);
}

/// wav 是不是 16 kHz 单声道：照文件头的 `fmt ` 块查（`voice_common::audio::read_wav` 会把几个声道合成一个，看不出来）。
///
/// # Errors
///
/// 不是 wav、找不到 `fmt `、采样率或者声道数不对：为什么。
pub fn check_format(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a WAV file".to_string());
    }
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let size = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]);
        let size = usize::try_from(size).unwrap_or(usize::MAX);
        if &bytes[at..at + 4] == b"fmt " {
            let field = bytes
                .get(at + 8..at + 16)
                .ok_or_else(|| "the WAV header is cut short".to_string())?;
            let channels = u16::from_le_bytes([field[2], field[3]]);
            let rate = u32::from_le_bytes([field[4], field[5], field[6], field[7]]);
            return if channels == 1 && rate == 16_000 {
                Ok(())
            } else {
                Err(format!(
                    "{rate} Hz, {channels} channel(s); give a 16 kHz mono WAV"
                ))
            };
        }
        at = at
            .saturating_add(8)
            .saturating_add(size)
            .saturating_add(size % 2);
    }
    Err("the WAV file has no fmt chunk".to_string())
}

/// 读测试用的麦克风文件：16 kHz 单声道的采样。
///
/// # Errors
///
/// 读不了、格式不对：为什么。
pub fn read_test_wav(path: &str) -> Result<Vec<f32>, String> {
    let bytes = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
    check_format(&bytes).map_err(|why| format!("{path}: {why}"))?;
    voice_common::audio::read_wav(&bytes)
        .map(|pcm| pcm.samples)
        .map_err(|why| format!("{path}: {}", why.0))
}

/// 一直收到 `quit`：设了测试的麦克风的喂那个文件，没设的开真的麦克风（`device` 是设备名，空的用默认的）。
pub fn run(test: Option<Vec<f32>>, device: &str, handle: &Handle, tap: &Tap, quit: &AtomicBool) {
    match test {
        Some(samples) => play_file(&samples, handle, tap, quit),
        None => hold_and_listen(device, handle, tap, quit),
    }
}

/// 照真实的速度喂：每 32 毫秒一块（照开始的时刻排，不积累误差），放完以后一直喂静音。
fn play_file(samples: &[f32], handle: &Handle, tap: &Tap, quit: &AtomicBool) {
    let began = Instant::now();
    let mut sent = 0usize;
    let mut blocks = samples.chunks(BLOCK);
    while !quit.load(Ordering::SeqCst) {
        let block = blocks
            .next()
            .map_or_else(|| vec![0.0; BLOCK], <[f32]>::to_vec);
        sent += 1;
        deliver(handle, tap, block);
        let due = began + Duration::from_millis(u64::try_from(sent * 32).unwrap_or(u64::MAX));
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
}

/// 拿锁、开麦、收，直到 `quit`；拿不到、开不了、出错的过一会儿再来（同一句只说一次）。
fn hold_and_listen(device: &str, handle: &Handle, tap: &Tap, quit: &AtomicBool) {
    let mut warned = None::<String>;
    let mut warn = |why: String| {
        if warned.as_deref() != Some(why.as_str()) {
            eprintln!("miyu-voice-trial: {why}");
            warned = Some(why);
        }
    };
    while !quit.load(Ordering::SeqCst) {
        let _lock = match MicLock::for_dictation() {
            Ok(lock) => lock,
            Err(LockError::Busy) => {
                std::thread::sleep(RETRY);
                continue;
            }
            Err(LockError::Unsafe(why)) => {
                warn(why);
                std::thread::sleep(RETRY * 5);
                continue;
            }
        };
        let mic = match Mic::open(Some(device).filter(|name| !name.is_empty())) {
            Ok(mic) => mic,
            Err(why) => {
                warn(why);
                std::thread::sleep(RETRY * 5);
                continue;
            }
        };
        let rate = i32::try_from(mic.rate).unwrap_or(48_000);
        let resampler = (mic.rate as usize != RATE)
            .then(|| LinearResampler::create(rate, 16_000))
            .flatten();
        while !quit.load(Ordering::SeqCst) {
            if let Some(why) = mic.failure() {
                warn(why);
                break;
            }
            let Some(chunk) = mic.chunks.recv_timeout(Duration::from_millis(100)) else {
                continue;
            };
            let block = match &resampler {
                Some(resampler) => resampler.resample(&chunk, false),
                None => chunk,
            };
            deliver(handle, tap, block);
        }
    }
}

#[cfg(test)]
mod tests;
