//! 登记声纹时收人声（施工 LV-33 乙）：照 LV-5 的 `enroll` 的做法从引擎开着的那个麦克风抄一份声音（`crate::host::capture::Tap`），
//! 引擎照常听；这里另用一个人声检测（同引擎的 Silero，静 0.1 秒算停了一下）只留有人声的块，攒够 [`TARGET_MS`] 毫秒的人声
//! 以后算一次声纹（同引擎的声纹模型）。最近一块的音量报给页面。

use voice_hear::{Embedder, RATE, Vad};

use crate::host::capture::{BLOCK, TAP_MAX};

/// 要攒够多少毫秒的人声：LV-5 的 `enroll` 从麦克风录的 10 秒（`TAP_MAX`）。
pub const TARGET_MS: u64 = 10_000;
/// 多久还没攒够算失败（`too_quiet`）。
pub const LIMIT_MS: u64 = 60_000;
/// 交一个文件登记时至少要多长的声音（LV-5 的 `enroll`：1 秒）。
pub const WAV_MIN: usize = RATE;

/// 收人声的那一套：人声检测、声纹提取。
pub struct Collector {
    vad: Box<dyn Vad + Send>,
    embedder: Box<dyn Embedder + Send>,
    /// 还不够一块的声音。
    pending: Vec<f32>,
    /// 攒下的人声。
    voiced: Vec<f32>,
    level: f32,
}

impl Collector {
    /// 用这一对人声检测、声纹提取。
    #[must_use]
    pub fn new(vad: Box<dyn Vad + Send>, embedder: Box<dyn Embedder + Send>) -> Collector {
        Collector {
            vad,
            embedder,
            pending: Vec::new(),
            voiced: Vec::new(),
            level: 0.0,
        }
    }

    /// 交一段 16 kHz 的声音：按 `BLOCK` 一块块交给人声检测，有人声的块留下；音量照最近一块算。
    pub fn feed(&mut self, samples: &[f32]) {
        self.pending.extend_from_slice(samples);
        let whole = self.pending.len() / BLOCK * BLOCK;
        let blocks: Vec<f32> = self.pending.drain(..whole).collect();
        for block in blocks.chunks(BLOCK) {
            self.vad.accept(block);
            self.level = level(block);
            if self.vad.voiced() && self.voiced.len() < TAP_MAX {
                self.voiced.extend_from_slice(block);
            }
        }
    }

    /// 攒了多少毫秒的人声。
    #[must_use]
    pub fn voiced_ms(&self) -> u64 {
        ms(self.voiced.len())
    }

    /// 最近一块的音量（0 到 1）。
    #[must_use]
    pub fn level(&self) -> f32 {
        self.level
    }

    /// 攒够了没有。
    #[must_use]
    pub fn full(&self) -> bool {
        self.voiced_ms() >= TARGET_MS
    }

    /// 算攒下的人声的声纹（最多 10 秒：声纹模型按最长的输入分配内存）；算不出来的是 `None`。
    pub fn voice(&mut self) -> Option<Vec<f32>> {
        let end = self.voiced.len().min(TAP_MAX);
        self.embedder.embed(&self.voiced[..end])
    }

    /// 交一个文件登记（LV-5 的 `enroll --wav`）：不看人声，太长的取中间 10 秒，至少 1 秒。交回声纹和用了多少毫秒的声音。
    ///
    /// # Errors
    ///
    /// 不到 1 秒（`bad_params`）、算不出声纹（`no_voiceprint`）。
    pub fn file_voice(&mut self, audio: &[f32]) -> Result<(Vec<f32>, u64), (&'static str, String)> {
        if audio.len() < WAV_MIN {
            return Err((
                "bad_params",
                "The voice is shorter than one second.".to_string(),
            ));
        }
        let skip = audio.len().saturating_sub(TAP_MAX) / 2;
        let middle = &audio[skip..audio.len().min(skip + TAP_MAX)];
        let voice = self.embedder.embed(middle).ok_or_else(|| {
            (
                "no_voiceprint",
                "No voiceprint could be taken from this audio.".to_string(),
            )
        })?;
        Ok((voice, ms(middle.len())))
    }
}

/// 多少个采样是多少毫秒。
fn ms(samples: usize) -> u64 {
    u64::try_from(samples.saturating_mul(1000) / RATE).unwrap_or(u64::MAX)
}

/// 一块声音的音量：均方根换成分贝，-60 dB 以下是 0，0 dB 是 1。
#[must_use]
pub fn level(block: &[f32]) -> f32 {
    if block.is_empty() {
        return 0.0;
    }
    let sum: f32 = block.iter().map(|x| x * x).sum();
    let rms = (sum / f32_from(block.len())).sqrt();
    if !(rms > 0.0 && rms.is_finite()) {
        return 0.0;
    }
    ((20.0 * rms.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

#[expect(clippy::cast_precision_loss, reason = "一块最多几千个采样")]
fn f32_from(n: usize) -> f32 {
    n as f32
}

#[cfg(test)]
mod tests;
