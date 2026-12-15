//! 花名册（施工 LV-5 第二节乙）：登记的人的名字和声纹向量，存在这个包的状态目录的 `people.json`（只存数值，不存录音），
//! 照登记的先后。谁是主人：配置 `owner_voice` 写的那个名字；没设时头一个登记的人。

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// 存花名册的文件。
pub const FILE: &str = "people.json";
/// 最多登记几个人（再登记的换掉同名的，新名字不收）。
pub const PEOPLE_MAX: usize = 32;

/// 登记的人。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct People {
    list: Vec<(String, Vec<f32>)>,
    file: Option<PathBuf>,
}

impl People {
    /// 从目录 `dir` 读（没有、读不出的是空的）。
    #[must_use]
    pub fn load(dir: Option<&Path>) -> People {
        let file = dir.map(|dir| dir.join(FILE));
        let saved: Value = file
            .as_deref()
            .and_then(|file| std::fs::read(file).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        let list = saved["people"]
            .as_array()
            .map(|people| {
                people
                    .iter()
                    .filter_map(|person| {
                        let name = person["name"].as_str()?.to_string();
                        let voice: Vec<f32> = person["voice"]
                            .as_array()?
                            .iter()
                            .filter_map(Value::as_f64)
                            .map(narrow)
                            .collect();
                        (!voice.is_empty()).then_some((name, voice))
                    })
                    .take(PEOPLE_MAX)
                    .collect()
            })
            .unwrap_or_default();
        People { list, file }
    }

    /// 登记（同名的换成新的声纹），存下来。交回是不是登记上了（满了的新名字不收）。
    ///
    /// # Errors
    ///
    /// 存不进文件：为什么。
    pub fn enroll(&mut self, name: &str, voice: Vec<f32>) -> Result<bool, String> {
        if let Some(person) = self.list.iter_mut().find(|(known, _)| known == name) {
            person.1 = voice;
        } else if self.list.len() < PEOPLE_MAX {
            self.list.push((name.to_string(), voice));
        } else {
            return Ok(false);
        }
        self.save().map(|()| true)
    }

    fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let people: Vec<Value> = self
            .list
            .iter()
            .map(|(name, voice)| json!({"name": name, "voice": voice}))
            .collect();
        let text = json!({"people": people}).to_string();
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        }
        std::fs::write(file, text).map_err(|error| format!("cannot save {FILE}: {error}"))
    }

    /// 登记的人，照先后。
    #[must_use]
    pub fn list(&self) -> &[(String, Vec<f32>)] {
        &self.list
    }

    /// 谁是主人：`owner_voice` 写了的是它（还没登记也算），没写的是头一个登记的人。
    #[must_use]
    pub fn owner(&self, owner_voice: &str) -> Option<String> {
        if owner_voice.is_empty() {
            self.list.first().map(|(name, _)| name.clone())
        } else {
            Some(owner_voice.to_string())
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "声纹的分量本来是 f32 存成的"
)]
fn narrow(value: f64) -> f32 {
    value as f32
}

#[cfg(test)]
mod tests;
