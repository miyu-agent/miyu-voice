//! 这个包的配置（清单里的 `voice-trial.*`，都可以不设）：AI 的名字、人格、预设、麦克风、谁是主人。改了以后程序下次启动时
//! 生效（试用包不做当场生效）。AI 的名字不写死：只用配置里的，空的就没有「叫名字」这个信号。

use serde_json::{Map, Value};

/// 配置键的前缀（同清单 `[package] prefix`）。
pub const PREFIX: &str = "voice-trial";

/// 包的配置。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    /// AI 的名字（一组），默认是空的。
    pub names: Vec<String>,
    /// 会话用的人格，空的照核心的默认。
    pub persona: String,
    /// 会话用的预设，空的照核心的默认。
    pub preset: String,
    /// 麦克风的设备名，空的用系统默认的。
    pub microphone: String,
    /// 花名册里哪个名字是主人；空的是头一个登记的人。
    pub owner_voice: String,
}

impl Settings {
    /// 照核心交来的配置读。
    #[must_use]
    pub fn from_config(config: &Map<String, Value>) -> Settings {
        let text = |key: &str| {
            config
                .get(&format!("{PREFIX}.{key}"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        let names = config
            .get(&format!("{PREFIX}.names"))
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
            microphone: text("microphone"),
            owner_voice: text("owner_voice"),
        }
    }
}

#[cfg(test)]
mod tests;
