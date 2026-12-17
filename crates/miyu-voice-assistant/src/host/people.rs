//! 认识的人（施工 LV-5 第二节乙，LV-33 甲）：登记的人的编号、名字、描述、是不是主人、登记的时刻和声纹向量，存在这个包的
//! 状态目录的 `people.json`（只存数值，不存录音），照登记的先后。
//!
//! 主人可以有多个，也可以一个都没有。LV-33 以前的文件（没有 `version`）里每个人只有名字和声纹：读进来以后照设置
//! `owner_voice` 原来的规则标出主人（填了名字的是那个人，没填的是头一个登记的人），写回去（[`People::migrate`]）；只做一次，
//! 之后不再看那个设置。

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use voice_hear::NAME_MAX;

/// 存的文件。
pub const FILE: &str = "people.json";
/// 最多登记几个人。
pub const PEOPLE_MAX: usize = 32;
/// 描述最多几个字（按字符算）。
pub const NOTE_MAX: usize = 200;
/// 文件的格式：LV-33 起是 2，没写的是以前的。
const VERSION: u64 = 2;

/// 一个认识的人。
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    /// 不变的编号。
    pub id: String,
    /// 名字（也是引擎花名册里的写法）。
    pub name: String,
    /// 描述（可以是空的）。
    pub note: String,
    /// 是不是主人。
    pub owner: bool,
    /// 登记的时刻（Unix 毫秒）；以前的文件里没有的是 `None`。
    pub enrolled_at: Option<u64>,
    /// 声纹向量。
    pub voice: Vec<f32>,
}

impl Person {
    /// 给页面、命令行看的那一条（不带声纹）。
    #[must_use]
    pub fn shown(&self) -> Value {
        json!({"id": self.id, "name": self.name, "note": self.note, "owner": self.owner,
               "enrolled_at": self.enrolled_at})
    }
}

/// 不收的原因：原因码和给人看的一句。
pub type Refused = (&'static str, String);

/// 认识的人。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct People {
    list: Vec<Person>,
    file: Option<PathBuf>,
    /// 读的是以前的文件，还没照旧的规则标过主人。
    old: bool,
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
        let mut people = People {
            list: Vec::new(),
            file,
            old: false,
        };
        for person in saved["people"].as_array().into_iter().flatten() {
            if people.list.len() >= PEOPLE_MAX {
                break;
            }
            let (Some(name), Some(voice)) = (person["name"].as_str(), person["voice"].as_array())
            else {
                continue;
            };
            let voice: Vec<f32> = voice.iter().filter_map(Value::as_f64).map(narrow).collect();
            if voice.is_empty() || people.named(name).is_some() {
                continue;
            }
            let id = person["id"]
                .as_str()
                .filter(|id| !id.is_empty() && people.get(id).is_none())
                .map_or_else(|| people.fresh_id(0), str::to_string);
            people.list.push(Person {
                id,
                name: name.to_string(),
                note: person["note"].as_str().unwrap_or_default().to_string(),
                owner: person["owner"] == true,
                enrolled_at: person["enrolled_at"].as_u64(),
                voice,
            });
        }
        people.old = saved["version"].as_u64().is_none() && !people.list.is_empty();
        people
    }

    /// 以前的文件照旧的规则标出主人、写回去（只做一次）：`owner_voice` 写了名字的是那个人（没登记的就谁都不是），没写的是头
    /// 一个登记的人。交回这一回做了没有。
    ///
    /// # Errors
    ///
    /// 存不进文件：为什么（这一回不算做了，下次起来再做）。
    pub fn migrate(&mut self, owner_voice: &str) -> Result<bool, String> {
        if !self.old {
            return Ok(false);
        }
        let owner_voice = owner_voice.trim();
        for (index, person) in self.list.iter_mut().enumerate() {
            person.owner = if owner_voice.is_empty() {
                index == 0
            } else {
                person.name == owner_voice
            };
        }
        self.save()?;
        self.old = false;
        Ok(true)
    }

    /// 登记的人，照先后。
    #[must_use]
    pub fn list(&self) -> &[Person] {
        &self.list
    }

    /// 编号是 `id` 的那个人。
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Person> {
        self.list.iter().find(|person| person.id == id)
    }

    fn named(&self, name: &str) -> Option<&Person> {
        self.list.iter().find(|person| person.name == name)
    }

    /// 标着主人的人的名字。
    #[must_use]
    pub fn owners(&self) -> Vec<String> {
        self.list
            .iter()
            .filter(|person| person.owner)
            .map(|person| person.name.clone())
            .collect()
    }

    /// 查一个名字（去掉两头空白以后）：不能是空的；最多 [`NAME_MAX`] 个字；不带控制字符；不以 `#` 开头、不以 `?`、`？`
    /// 结尾（引擎给没登记的人的写法）；不和编号不是 `except` 的人重名。交回去掉空白以后的名字。
    ///
    /// # Errors
    ///
    /// 不行的：`bad_name` 和为什么。
    pub fn check_name(&self, name: &str, except: Option<&str>) -> Result<String, Refused> {
        let name = name.trim();
        if name.is_empty()
            || name.chars().count() > NAME_MAX
            || name.chars().any(char::is_control)
            || name.starts_with('#')
            || name.ends_with('?')
            || name.ends_with('？')
        {
            return Err((
                "bad_name",
                format!(
                    "Give a name of 1 to {NAME_MAX} characters, not starting with # or ending with ?."
                ),
            ));
        }
        match self.named(name) {
            Some(other) if Some(other.id.as_str()) != except => {
                Err(("bad_name", format!("Someone is already called {name}.")))
            }
            _ => Ok(name.to_string()),
        }
    }

    /// 查一段描述：去掉两头空白以后最多 [`NOTE_MAX`] 个字。
    ///
    /// # Errors
    ///
    /// 太长的：`bad_params` 和为什么。
    pub fn check_note(note: &str) -> Result<String, Refused> {
        let note = note.trim();
        if note.chars().count() > NOTE_MAX {
            return Err((
                "bad_params",
                format!("The note is longer than {NOTE_MAX} characters."),
            ));
        }
        Ok(note.to_string())
    }

    /// 还能不能再加一个人。
    #[must_use]
    pub fn full(&self) -> bool {
        self.list.len() >= PEOPLE_MAX
    }

    /// 新加一个人（名字、描述要先查过），存下来，交回这一条。`now` 是登记的时刻（Unix 毫秒）。
    ///
    /// # Errors
    ///
    /// 满了（`full`）、存不进文件（`io`）。
    pub fn add(
        &mut self,
        name: String,
        note: String,
        owner: bool,
        voice: Vec<f32>,
        now: u64,
    ) -> Result<Person, Refused> {
        if self.full() {
            return Err((
                "full",
                format!("At most {PEOPLE_MAX} people can be enrolled."),
            ));
        }
        let person = Person {
            id: self.fresh_id(now),
            name,
            note,
            owner,
            enrolled_at: Some(now),
            voice,
        };
        self.list.push(person.clone());
        self.save().map_err(|why| ("io", why))?;
        Ok(person)
    }

    /// 改编号是 `id` 的那个人：给了的才改（名字、描述要先查过）；`voice` 有的是重录，登记的时刻换成 `now`。存下来，交回改好
    /// 的那一条和原来的名字。
    ///
    /// # Errors
    ///
    /// 没有这个人（`not_found`）、存不进文件（`io`）。
    pub fn change(
        &mut self,
        id: &str,
        change: Change,
        now: u64,
    ) -> Result<(Person, String), Refused> {
        let person = self
            .list
            .iter_mut()
            .find(|person| person.id == id)
            .ok_or_else(|| ("not_found", format!("Nobody has the id {id}.")))?;
        let before = person.name.clone();
        if let Some(name) = change.name {
            person.name = name;
        }
        if let Some(note) = change.note {
            person.note = note;
        }
        if let Some(owner) = change.owner {
            person.owner = owner;
        }
        if let Some(voice) = change.voice {
            person.voice = voice;
            person.enrolled_at = Some(now);
        }
        let changed = person.clone();
        self.save().map_err(|why| ("io", why))?;
        Ok((changed, before))
    }

    /// 删掉编号是 `id` 的那个人，存下来，交回删掉的那一条。
    ///
    /// # Errors
    ///
    /// 没有这个人（`not_found`）、存不进文件（`io`）。
    pub fn remove(&mut self, id: &str) -> Result<Person, Refused> {
        let index = self
            .list
            .iter()
            .position(|person| person.id == id)
            .ok_or_else(|| ("not_found", format!("Nobody has the id {id}.")))?;
        let removed = self.list.remove(index);
        self.save().map_err(|why| ("io", why))?;
        Ok(removed)
    }

    /// 一个没用过的编号：`p` 加上十六进制的毫秒数，撞了往后挪。
    fn fresh_id(&self, now: u64) -> String {
        let mut n = now;
        loop {
            let id = format!("p{n:x}");
            if self.get(&id).is_none() {
                return id;
            }
            n = n.wrapping_add(1);
        }
    }

    fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        let people: Vec<Value> = self
            .list
            .iter()
            .map(|person| {
                let mut saved = person.shown();
                saved["voice"] = json!(person.voice);
                saved
            })
            .collect();
        let text = json!({"version": VERSION, "people": people}).to_string();
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
        }
        std::fs::write(file, text).map_err(|error| format!("cannot save {FILE}: {error}"))
    }
}

/// [`People::change`] 要改的：`None` 的不动。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    /// 新的名字。
    pub name: Option<String>,
    /// 新的描述。
    pub note: Option<String>,
    /// 是不是主人。
    pub owner: Option<bool>,
    /// 新的声纹（重录）。
    pub voice: Option<Vec<f32>>,
}

/// 现在的 Unix 毫秒。
#[must_use]
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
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
