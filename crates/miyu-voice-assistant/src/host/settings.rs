//! 这个包的配置（清单里的 `voice-assistant.*`，都可以不设；施工 LV-55 以前是试用包的 `voice-trial.*`）：AI 的名字、人格、预设、麦克风。改了以后程序下次启动时生效（试用包
//! 不做当场生效）。AI 的名字不写死：只用配置里的，空的就没有「叫名字」这个信号。谁是主人从施工 LV-33 起记在认识的人里
//! （[`crate::host::people`]）。

use serde_json::{Map, Value};

/// 配置键的前缀（同清单 `[package] prefix`）。
pub const PREFIX: &str = "voice-assistant";

/// 直播里没叫它的话，默认安静多久才问一次模型（毫秒，施工 LV-92）：项目主人 2026-12-26 定 4 秒，2026-12-30 改成 3 秒。
pub const TALK_MS: u64 = 3_000;
/// 最多多久（毫秒，同清单里的 `max`）。
const TALK_MAX_MS: f64 = 30_000.0;

/// 包的配置。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// AI 的名字（一组），默认是空的。
    pub names: Vec<String>,
    /// 会话用的人格，空的照核心的默认。
    pub persona: String,
    /// 会话用的预设，空的照核心的默认。
    pub preset: String,
    /// 直播里没叫它的话，安静多久才问一次模型（毫秒，施工 LV-92）；没设的是 [`TALK_MS`]。
    pub talk_ms: Option<u64>,
    /// 麦克风的设备名，空的用系统默认的。
    pub microphone: String,
    /// 以前的设置「主人的声音」（施工 LV-33 起清单里删掉了）：只在以前的 `people.json` 头一回读进来时照它标出主人。核心只把
    /// 清单里声明的配置交给包，删掉以后这一格总是空的（那时照「头一个登记的人」）。
    pub owner_voice: String,
}

impl Settings {
    /// 照核心交来的配置读（试用包的前缀 [`PREFIX`]，测试用）。
    #[cfg(test)]
    #[must_use]
    pub fn from_config(config: &Map<String, Value>) -> Settings {
        Settings::from_config_in(config, PREFIX)
    }

    /// 照核心交来的配置读，键的前缀是 `prefix`（施工 LV-55：语音助手的是 `voice-assistant`）。
    #[must_use]
    pub fn from_config_in(config: &Map<String, Value>, prefix: &str) -> Settings {
        let text = |key: &str| {
            config
                .get(&format!("{prefix}.{key}"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let names = config
            .get(&format!("{prefix}.names"))
            .and_then(Value::as_array)
            .map(|names| {
                names
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Settings {
            names,
            persona: text("persona"),
            preset: text("preset"),
            talk_ms: config
                .get(&format!("{prefix}.reply_wait"))
                .and_then(Value::as_f64)
                .map(millis),
            microphone: text("microphone"),
            owner_voice: text("owner_voice"),
        }
    }
}

/// 配置里的秒换成毫秒。
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "夹在 0 到 TALK_MAX_MS 之间"
)]
fn millis(seconds: f64) -> u64 {
    (seconds * 1_000.0).clamp(0.0, TALK_MAX_MS).round() as u64
}

#[cfg(test)]
mod tests;
