//! 收音（施工 LV-5 第二节丁）：`voice_common::mic` 开麦，重采样到 16 kHz，一块块交给引擎的耳朵；整机的麦克风锁照听写的拿法
//! 拿（`MicLock::for_dictation`：立「想要」的记号，语音助手看到就让出来）。拿不到的过一会儿再试，设备出错的关了重开。
//!
//! 测试用的「麦克风」：设了 `MIYU_TALK_TEST_MIC=<wav>` 就不开真的麦克风、不碰麦克风锁，照真实的速度喂这个文件，放完以后
//! 一直喂静音。文件必须是 16 kHz 单声道（照 wav 头查），不是的话报错退出，不悄悄地喂。
//!
//! 第二段（施工 LV-6，测压低和打断用）：再设 `MIYU_TALK_TEST_MIC_AFTER=<wav>` 和 `MIYU_TALK_TEST_MIC_CUE=<路径>`。喂声音的线程
//! 每喂一块看一次这个路径，文件出现以后，从下一块起把第二段叠进喂的声音里（两段的采样相加，夹在 -1 到 1）喂一遍，只喂一次。
//! 两个变量要一起设，只设一个的报错退出。不用信号，不加依赖。
//!
//! 登记声纹（施工 LV-33 的 `people.enroll.start`，不带 `wav` 的）时，收到的每一块抄一份进 [`Tap`]，交给引擎的换成同样长的静音。
//!
//! 施工 LV-47 丁：宿主起来时先起这个线程（先拿锁、开麦克风，再加载模型）；引擎起来以前收到的声音丢掉（不攒、不补）。测试用的
//! 录音照旧等引擎起来以后才开始喂（它不碰锁，提前喂只会丢掉开头）。麦克风的状态记进 [`MicStatus`]，`miyu listen status` 报。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use sherpa_onnx::LinearResampler;
use voice_common::mic::Mic;
use voice_common::mic_lock::{LockError, MicLock};
use voice_engine::Handle;
use voice_hear::RATE;

use crate::host::mic::{MicState, MicStatus};

/// 测试用的麦克风文件。
pub const TEST_MIC: &str = "MIYU_TALK_TEST_MIC";
/// 测试用的第二段。
pub const TEST_MIC_AFTER: &str = "MIYU_TALK_TEST_MIC_AFTER";
/// 第二段的记号文件：出现以后叠进第二段。
pub const TEST_MIC_CUE: &str = "MIYU_TALK_TEST_MIC_CUE";
/// 一块多少个采样（16 kHz 下 32 毫秒）。
pub const BLOCK: usize = 512;
/// 拿不到麦克风时隔多久再试。
const RETRY: Duration = Duration::from_secs(1);

/// 抄一份收到的声音（登记声纹用）：`Some` 的时候往里加，最多 [`TAP_MAX`] 个采样。
pub type Tap = Arc<Mutex<Option<Vec<f32>>>>;
/// 抄的最多多少个采样：16 kHz 的 10 秒。
pub const TAP_MAX: usize = RATE * 10;

/// 收到的一块：交给引擎，抄一份。
pub(crate) fn deliver(handle: &Handle, tap: &Tap, block: Vec<f32>) {
    let enrolling = {
        let mut tap = tap.lock().unwrap_or_else(PoisonError::into_inner);
        match tap.as_mut() {
            Some(copy) => {
                let room = TAP_MAX.saturating_sub(copy.len());
                copy.extend(block.iter().take(room));
                true
            }
            None => false,
        }
    };
    if enrolling {
        // 登记当中这段声音是照着念的，不是对话：引擎听到的是同样长的静音，不识别、不记进会话、不为它开一轮（施工 LV-33）。
        handle.hear(vec![0.0; block.len()]);
    } else {
        handle.hear(block);
    }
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

/// 测试用的麦克风：喂的文件，和看到记号文件以后叠进去的第二段。
pub struct TestMic {
    main: Vec<f32>,
    after: Option<(Vec<f32>, PathBuf)>,
}

impl TestMic {
    /// 照环境变量建：没设 [`TEST_MIC`] 的交回 `None`（开真的麦克风）。
    ///
    /// # Errors
    ///
    /// 文件读不了、格式不对，第二段和记号文件只设了一个：为什么（带着变量名）。
    pub fn from_env() -> Result<Option<TestMic>, String> {
        let var = |name: &str| std::env::var(name).ok();
        let Some(main) = var(TEST_MIC) else {
            return Ok(None);
        };
        TestMic::open(
            &main,
            var(TEST_MIC_AFTER).as_deref(),
            var(TEST_MIC_CUE).as_deref(),
        )
        .map(Some)
    }

    /// 读 `main`；`after` 和 `cue` 要么都有，要么都没有。
    ///
    /// # Errors
    ///
    /// 同 [`TestMic::from_env`]。
    pub fn open(main: &str, after: Option<&str>, cue: Option<&str>) -> Result<TestMic, String> {
        let after = match (after, cue) {
            (None, None) => None,
            (Some(after), Some(cue)) => Some((
                read_test_wav(after).map_err(|why| format!("{TEST_MIC_AFTER}: {why}"))?,
                PathBuf::from(cue),
            )),
            _ => {
                return Err(format!(
                    "set both {TEST_MIC_AFTER} and {TEST_MIC_CUE}, or neither"
                ));
            }
        };
        let main = read_test_wav(main).map_err(|why| format!("{TEST_MIC}: {why}"))?;
        Ok(TestMic { main, after })
    }
}

/// 一块一块地出测试的声音：先是喂的文件，完了是静音；第二段从看到记号以后的下一块起叠进去，只叠一次。
pub(crate) struct Feeder {
    main: Vec<f32>,
    at: usize,
    after: Vec<f32>,
    /// 第二段叠到哪里了；还没开始、已经叠完的是 `None`。
    after_at: Option<usize>,
    /// 还在等的记号文件；看到了（或者没有第二段）是 `None`。
    cue: Option<PathBuf>,
}

impl Feeder {
    pub(crate) fn new(mic: TestMic) -> Feeder {
        let (after, cue) = mic
            .after
            .map_or((Vec::new(), None), |(after, cue)| (after, Some(cue)));
        Feeder {
            main: mic.main,
            at: 0,
            after,
            after_at: None,
            cue,
        }
    }

    /// 下一块（[`BLOCK`] 个采样）。
    pub(crate) fn next_block(&mut self) -> Vec<f32> {
        let mut block = vec![0.0; BLOCK];
        if let Some(main) = self.main.get(self.at..) {
            for (slot, sample) in block.iter_mut().zip(main) {
                *slot = *sample;
            }
        }
        self.at = self.at.saturating_add(BLOCK);
        if let Some(from) = self.after_at {
            let rest = self.after.get(from..).unwrap_or_default();
            for (slot, sample) in block.iter_mut().zip(rest) {
                *slot = (*slot + *sample).clamp(-1.0, 1.0);
            }
            let next = from.saturating_add(BLOCK);
            self.after_at = (next < self.after.len()).then_some(next);
        }
        block
    }

    /// 还在等的记号文件。
    pub(crate) fn cue(&self) -> Option<&Path> {
        self.cue.as_deref()
    }

    /// 记号文件出现了：从下一块起叠进第二段（只一次）。
    pub(crate) fn cued(&mut self) {
        if self.cue.take().is_some() && !self.after.is_empty() {
            self.after_at = Some(0);
        }
    }
}

/// 一直收到 `quit`：设了测试的麦克风的喂那个文件，没设的开真的麦克风（`device` 是设备名，空的用默认的）。`handle` 是引擎
/// 起来以后才有的口子（施工 LV-47 丁），麦克风的状态记进 `mic`。
pub fn run(
    test: Option<TestMic>,
    device: &str,
    handle: &OnceLock<Handle>,
    tap: &Tap,
    quit: &AtomicBool,
    mic: &MicStatus,
) {
    match test {
        Some(test) => {
            mic.set(MicState::Test);
            // 测试用的录音等引擎起来再喂：时间照喂的第一块起算。
            while handle.get().is_none() {
                if quit.load(Ordering::SeqCst) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            if let Some(handle) = handle.get() {
                play_file(Feeder::new(test), handle, tap, quit);
            }
        }
        None => hold_and_listen(device, handle, tap, quit, mic),
    }
}

/// 照真实的速度喂测试的声音，放完以后一直喂静音。
fn play_file(mut feeder: Feeder, handle: &Handle, tap: &Tap, quit: &AtomicBool) {
    let began = Instant::now();
    let mut sent = 0usize;
    while !quit.load(Ordering::SeqCst) {
        let block = feeder.next_block();
        sent += 1;
        deliver(handle, tap, block);
        if feeder.cue().is_some_and(Path::exists) {
            feeder.cued();
        }
        let due = began + Duration::from_millis(u64::try_from(sent * 32).unwrap_or(u64::MAX));
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
    }
}

/// 拿麦克风锁、开麦克风、一块块交给引擎（引擎还没起来的丢掉）；拿不到锁的过一会儿再试，设备出错的关了重开。出错只在
/// 原因变了时印一行。
fn hold_and_listen(
    device: &str,
    handle: &OnceLock<Handle>,
    tap: &Tap,
    quit: &AtomicBool,
    status: &MicStatus,
) {
    let mut warned = None::<String>;
    let mut warn = |why: String| {
        if warned.as_deref() != Some(why.as_str()) {
            eprintln!("miyu-voice-assistant: {why}");
            warned = Some(why);
        }
    };
    while !quit.load(Ordering::SeqCst) {
        let _lock = match MicLock::for_dictation() {
            Ok(lock) => lock,
            Err(LockError::Busy) => {
                status.waiting();
                std::thread::sleep(RETRY);
                continue;
            }
            Err(LockError::Unsafe(why)) => {
                status.set(MicState::Failed(why.clone()));
                warn(why);
                std::thread::sleep(RETRY * 5);
                continue;
            }
        };
        let mic = match Mic::open(Some(device).filter(|name| !name.is_empty())) {
            Ok(mic) => mic,
            Err(why) => {
                status.set(MicState::Failed(why.clone()));
                warn(why);
                std::thread::sleep(RETRY * 5);
                continue;
            }
        };
        status.set(MicState::Open);
        let rate = i32::try_from(mic.rate).unwrap_or(48_000);
        let resampler = (mic.rate as usize != RATE)
            .then(|| LinearResampler::create(rate, 16_000))
            .flatten();
        while !quit.load(Ordering::SeqCst) {
            if let Some(why) = mic.failure() {
                status.set(MicState::Failed(why.clone()));
                warn(why);
                break;
            }
            let Some(chunk) = mic.chunks.recv_timeout(Duration::from_millis(100)) else {
                continue;
            };
            // 引擎还没起来（模型在加载）：这一块丢掉。
            let Some(handle) = handle.get() else {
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
