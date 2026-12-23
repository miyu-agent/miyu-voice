//! 麦克风的状态（施工 LV-47 丁）：`miyu listen status` 报一行。收音的线程改它，`status` 读它。真的收麦的是语音助手自己的
//! 线程（`src/capture.rs`，施工 LV-68 起它也写这里）；宿主自己的（`host/capture.rs`）只在端到端测试里喂录音。
//!
//! 起来时收音的线程先拿麦克风锁、开麦克风，再加载模型（`service.rs`）；拿不到锁的从第一次拿不到起算等了多久（今天以前项目
//! 主人的引擎就这样一声不吭地等了几个小时）。

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use serde_json::{Value, json};

/// 麦克风现在怎样。
#[derive(Debug, Clone, PartialEq)]
pub enum MicState {
    /// 还没开始拿。
    Starting,
    /// 测试用的录音（不碰锁）。
    Test,
    /// 开着。
    Open,
    /// AI 在说话，先关着：关了「说话时可以打断 AI」的，说完再开（施工 LV-68）。
    Paused,
    /// 锁被别的程序占着：从这个时刻起拿不到。
    Waiting(Instant),
    /// 打不开：为什么。
    Failed(String),
}

/// 收音的线程和 `status` 共用的麦克风状态。
#[derive(Debug)]
pub struct MicStatus(Mutex<MicState>);

impl Default for MicStatus {
    fn default() -> MicStatus {
        MicStatus(Mutex::new(MicState::Starting))
    }
}

impl MicStatus {
    fn lock(&self) -> std::sync::MutexGuard<'_, MicState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// 换成 `state`。
    pub fn set(&self, state: MicState) {
        *self.lock() = state;
    }

    /// 拿不到锁：已经在等的接着算，不重新起算。
    pub fn waiting(&self) {
        let mut state = self.lock();
        if !matches!(*state, MicState::Waiting(_)) {
            *state = MicState::Waiting(Instant::now());
        }
    }

    /// 现在的状态。
    pub fn get(&self) -> MicState {
        self.lock().clone()
    }

    /// 给 `status` 的：`{state, waited_s, text}`，`text` 照 `language`（`zh`、`en`、`ja`，别的当成 `en`）。
    pub fn json(&self, language: &str) -> Value {
        let state = self.get();
        let waited = match &state {
            MicState::Waiting(since) => Some(since.elapsed().as_secs()),
            _ => None,
        };
        let name = match &state {
            MicState::Starting => "starting",
            MicState::Test => "test",
            MicState::Open => "open",
            MicState::Paused => "paused",
            MicState::Waiting(_) => "waiting",
            MicState::Failed(_) => "error",
        };
        json!({"state": name, "waited_s": waited, "text": text(language, &state, waited.unwrap_or(0))})
    }
}

/// 给人看的那一行。
pub fn text(language: &str, state: &MicState, waited: u64) -> String {
    match (language, state) {
        ("zh", MicState::Starting) => "麦克风：还没打开".to_string(),
        ("zh", MicState::Test) => "麦克风：测试用的录音".to_string(),
        ("zh", MicState::Open) => "麦克风：开着".to_string(),
        ("zh", MicState::Paused) => "麦克风：AI 说话时关闭，说完后打开".to_string(),
        ("zh", MicState::Waiting(_)) => format!("麦克风被别的程序占着，已经等了 {waited} 秒"),
        ("zh", MicState::Failed(why)) => format!("麦克风打不开：{why}"),
        ("ja", MicState::Starting) => "マイク：まだ開いていません".to_string(),
        ("ja", MicState::Test) => "マイク：テスト用の録音".to_string(),
        ("ja", MicState::Open) => "マイク：オン".to_string(),
        ("ja", MicState::Paused) => {
            "マイク：AI が話している間はオフ、話し終わるとオンになります".to_string()
        }
        ("ja", MicState::Waiting(_)) => {
            format!("マイクはほかのプログラムが使用中です。{waited} 秒待っています")
        }
        ("ja", MicState::Failed(why)) => format!("マイクを開けません：{why}"),
        (_, MicState::Starting) => "Microphone: not opened yet".to_string(),
        (_, MicState::Test) => "Microphone: test recording".to_string(),
        (_, MicState::Open) => "Microphone: open".to_string(),
        (_, MicState::Paused) => {
            "Microphone: off while the AI is speaking, on again afterwards".to_string()
        }
        (_, MicState::Waiting(_)) => {
            format!("Microphone: held by another program; waited {waited} s so far")
        }
        (_, MicState::Failed(why)) => format!("Microphone: cannot be opened: {why}"),
    }
}

#[cfg(test)]
mod tests;
