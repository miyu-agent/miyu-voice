//! 从试用包搬过来（施工 LV-55，主会话 12-17 定：只有项目主人装过试用包，读一次、搬过去，不留长期的兼容路）：起来时看一眼，
//! 这个包的状态目录里还没有记号 [`MARK`] 的做一次（文件在程序一起来时，设置在连上核心以后）：
//!
//! - 认识的人（`people.json`，只存声纹数值）：试用包的状态目录（和这个包的状态目录同一层的 `voice-trial`）里有、这里没有的拷过来；
//! - 声纹模型（`wespeaker-zh-cnceleb-resnet34`）：试用包的缓存目录里下好了、这里没有的拷过来，省得再下 26 MB；
//! - 设置：试用包的 AI 的名字、人格、预设、麦克风（`voice-trial.*`）有值、这里同名的那一项没设的，照抄（`config.set`）。核心不认
//!   试用包的键了（卸了）的读不到，就不抄。
//!
//! 做完写记号，以后不再看。哪一样没成的记一行日志，不挡着起来；用户没装过试用包的什么都没有，只写记号。

use std::path::Path;

use miyu_ext::Core;
use serde_json::{Value, json};

/// 搬过了的记号（在这个包的状态目录里）。
pub const MARK: &str = "migrated-from-voice-trial";
/// 试用包的编号（状态、缓存目录的名字，配置键的前缀）。
const TRIAL: &str = "voice-trial";
/// 抄的几项设置（两个包同名）。
const KEYS: [&str; 4] = ["names", "persona", "preset", "microphone"];
/// 声纹模型的目录名（同宿主的 `models.rs`）。
const SPEAKER_DIR: &str = "wespeaker-zh-cnceleb-resnet34";

/// 程序一起来（宿主读 `people.json` 以前）调：没搬过的把文件搬一次。
pub fn files_once(state: &Path, cache: &Path) {
    if state.join(MARK).exists() {
        return;
    }
    for why in files(state, cache) {
        eprintln!("miyu-voice-assistant: migrate: {why}");
    }
}

/// 连上核心以后调：没搬过的把设置抄一次，写记号（以后两样都不再看）。
pub fn settings_once(core: &Core, state: &Path) {
    if state.join(MARK).exists() {
        return;
    }
    if let Err(why) = settings(core) {
        eprintln!("miyu-voice-assistant: migrate: {why}");
    }
    let marked = std::fs::create_dir_all(state).and_then(|()| std::fs::write(state.join(MARK), ""));
    if let Err(error) = marked {
        eprintln!("miyu-voice-assistant: migrate: {error}");
    }
}

/// 拷 `people.json` 和声纹模型：交回没成的几样为什么。
pub fn files(state: &Path, cache: &Path) -> Vec<String> {
    let mut trouble = Vec::new();
    let sibling = |dir: &Path| dir.parent().map(|parent| parent.join(TRIAL));
    if let Some(trial) = sibling(state) {
        let (from, to) = (trial.join("people.json"), state.join("people.json"));
        if from.is_file()
            && !to.exists()
            && let Err(error) =
                std::fs::create_dir_all(state).and_then(|()| std::fs::copy(&from, &to))
        {
            trouble.push(format!("{}: {error}", from.display()));
        }
    }
    if let Some(trial) = sibling(cache) {
        let (from, to) = (trial.join(SPEAKER_DIR), cache.join(SPEAKER_DIR));
        if from.join(".done").is_file()
            && !to.exists()
            && let Err(why) = copy_dir(&from, &to)
        {
            trouble.push(format!("{}: {why}", from.display()));
        }
    }
    trouble
}

/// 拷一层目录（模型目录里只有文件）。拷到一半出错的删掉拷了的，免得留下没有校验过的半份。
fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    let copied = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)? {
            let entry = entry?;
            if entry.file_type()?.is_file() {
                std::fs::copy(entry.path(), to.join(entry.file_name()))?;
            }
        }
        Ok(())
    })();
    copied.map_err(|error| {
        let _ = std::fs::remove_dir_all(to);
        error.to_string()
    })
}

/// 抄设置：试用包那一项有值、这个包同名的那一项没设的。一项一项问：核心不认的键（试用包卸了）整条回 `unknown_config_key`，
/// 那一项当没有。
fn settings(core: &Core) -> Result<(), String> {
    let mut items = serde_json::Map::new();
    for key in KEYS {
        for name in [format!("{TRIAL}.{key}"), format!("voice-assistant.{key}")] {
            if let Ok(got) = core.call("config.get", json!({"keys": [name]}))
                && let Some(item) = got["items"].get(&name)
            {
                items.insert(name, item.clone());
            }
        }
    }
    let changes = changes(&Value::Object(items));
    if changes.is_empty() {
        return Ok(());
    }
    core.call("config.set", json!({"changes": changes}))
        .map(drop)
        .map_err(|error| format!("config.set: {error}"))
}

/// `config.get` 的 `items` 里，试用包有值、这个包没设（空的）的几项，写成 `config.set` 的 `changes`。
#[must_use]
pub fn changes(items: &Value) -> Vec<Value> {
    let empty = |value: &Value| {
        value.is_null()
            || value.as_str().is_some_and(|text| text.trim().is_empty())
            || value.as_array().is_some_and(Vec::is_empty)
    };
    KEYS.iter()
        .filter_map(|key| {
            let old = &items[format!("{TRIAL}.{key}")]["value"];
            let now = &items[format!("voice-assistant.{key}")]["value"];
            (!empty(old) && empty(now))
                .then(|| json!({"key": format!("voice-assistant.{key}"), "value": old}))
        })
        .collect()
}

#[cfg(test)]
mod tests;
