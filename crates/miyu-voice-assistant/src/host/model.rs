//! 自己的会话用哪个对话模型（施工 LV-65）：设置项 `<前缀>.model`，不选的跟随默认的对话模型。
//!
//! 核心造会话时把那一刻的默认模型记进会话，以后一直用它；`session.configure` 的 `model: null` 让会话改成每一轮照当时的
//! `models.chat`（核心 `docs/zh/reference/sessions.md`）。所以会话开好以后照设置对一次：没选的发 `null`，选了的发那个引用。
//! 对过的记在状态目录的 [`FILE`]，一个会话一项；记着的和设置一样就不再发，人在终端、网页里给这个会话单独换的模型不会被改回去。
//! 开着的时候改了设置，不看记录，当场发一次（两个入口，后改的算数）。
//!
//! 选的模型不可用（核心回 `unknown_model`：供应商或者模型池已经删除）时改成跟随默认，记下「这个值退回过」：下次开会话再试一次
//! 选的那个，仍然不可用就不再发 `null`。早就照选的对过的会话不会再发，供应商删了也收不到 `unknown_model`，所以会话开好以后用
//! `model.list` 看一眼它还在不在（[`SessionModel::check`]）。
//!
//! 模型没有设上不影响开会话：被拒、超时的只写一行记录。场景里的会话归交来场景的包管，这里不碰（[`crate::host::desk`]）。

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use miyu_ext::Core;
use serde_json::{Map, Value, json};

use crate::host::journal::Journal;

/// 记录的文件名。不并进 `session.json`：那一份由另一个线程整份重写，两边同时写会丢掉一边的。
pub const FILE: &str = "model.json";
/// 设模型最多等多久。
const SET_WAIT: Duration = Duration::from_secs(5);
/// 看选的模型还在不在最多等多久。
const LOOK_WAIT: Duration = Duration::from_secs(2);

/// 会话没有了（`session_not_found`）：由调用的一方照现有的路子重开。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gone;

/// 一个会话上一次照设置的哪个值对过。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Matched {
    /// 设置的值，`None` 是没有选。
    model: Option<String>,
    /// 选的那个当时不可用，会话已经改成跟随默认。
    fell_back: bool,
}

/// 照设置给会话设模型的那一个。
pub struct SessionModel {
    /// 设置项的完整键。
    key: String,
    /// 状态目录，没有的记不了。
    dir: Option<PathBuf>,
    journal: Arc<Journal>,
    /// 最近一次发现不可用、已经改成跟随默认的那个选择。
    gone: Mutex<Option<String>>,
}

impl Default for SessionModel {
    fn default() -> SessionModel {
        SessionModel::new("", None, Arc::new(Journal::new(None)))
    }
}

impl SessionModel {
    /// 设置项是 `<prefix>.model`，记录放在状态目录 `dir`。
    #[must_use]
    pub fn new(prefix: &str, dir: Option<&Path>, journal: Arc<Journal>) -> SessionModel {
        SessionModel {
            key: format!("{prefix}.model"),
            dir: dir.map(Path::to_path_buf),
            journal,
            gone: Mutex::new(None),
        }
    }

    /// 现在的设置（`<供应商>/<模型>` 或 `@<池>`），没有选的是 `None`。
    #[must_use]
    pub fn wanted(&self, core: &Core) -> Option<String> {
        let config = core.config();
        let text = config.get(&self.key).and_then(Value::as_str)?.trim();
        (!text.is_empty()).then(|| text.to_string())
    }

    /// 现在选的模型不可用，会话已经改用默认的（给状态用）。
    #[must_use]
    pub fn unavailable(&self, core: &Core) -> bool {
        let gone = self.gone.lock().unwrap_or_else(PoisonError::into_inner);
        gone.is_some() && *gone == self.wanted(core)
    }

    /// 会话刚造好或者找回来（`venue.session` 之后、交给别人用之前）：新造的（`created`）、没有记录的、记录和设置不一样的
    /// 照设置发一次。交回会话开好以后要不要再看一眼选的模型还在不在（[`SessionModel::check`]）。
    #[must_use]
    pub fn opened(&self, core: &Core, session: &str, created: bool) -> bool {
        // 没有状态目录的记不了，不能每次开都发一遍：只在新造的时候发。
        if !created && self.dir.is_none() {
            return false;
        }
        let wanted = self.wanted(core);
        let before = self.matched(session);
        let same = before.as_ref().is_some_and(|before| before.model == wanted);
        let fell_back = before.is_some_and(|before| before.fell_back);
        if !created && same && !fell_back {
            self.set_gone(None);
            return wanted.is_some();
        }
        // 刚交出来的会话不会没有；真没有了，下一次用到它时照现有的路子重开。
        let _ = self.set(core, session, wanted, !created && same);
        false
    }

    /// 会话开好以后看一眼：早就照选的模型对过的，那个模型已经不可用的改成跟随默认。查不成的当作还在。
    pub fn check(&self, core: &Core, session: &str) {
        let Some(wanted) = self.wanted(core) else {
            return;
        };
        let matched = Matched {
            model: Some(wanted.clone()),
            fell_back: false,
        };
        if self.matched(session) == Some(matched) && !listed(core, &wanted) {
            let _ = self.fall_back(core, session, wanted);
        }
    }

    /// 开着的时候改了设置：不看记录，当场照新的发一次，下一轮生效。
    ///
    /// # Errors
    ///
    /// 会话没有了。
    pub fn changed(&self, core: &Core, session: &str) -> Result<(), Gone> {
        self.set(core, session, self.wanted(core), false)
    }

    /// 照 `wanted` 设。`tried` 是这个会话已经为这个值退回过：仍然不可用时不再发 `null`（人后来单独换的模型留着）。
    fn set(
        &self,
        core: &Core,
        session: &str,
        wanted: Option<String>,
        tried: bool,
    ) -> Result<(), Gone> {
        let refused = match self.configure(core, session, wanted.as_deref()) {
            Ok(()) => {
                let matched = Matched {
                    model: wanted,
                    fell_back: false,
                };
                self.record(session, Some(&matched));
                self.set_gone(None);
                return Ok(());
            }
            Err(reason) => reason,
        };
        match (refused.as_str(), wanted) {
            ("session_not_found", _) => Err(Gone),
            ("unknown_model", Some(wanted)) if tried => {
                self.set_gone(Some(wanted));
                Ok(())
            }
            ("unknown_model", Some(wanted)) => self.fall_back(core, session, wanted),
            // 设没设上说不准（例如超时）：不留记录，下次开会话再发。
            _ => {
                self.record(session, None);
                Ok(())
            }
        }
    }

    /// 选的 `wanted` 不可用：会话改成跟随默认，记下为它退回过。
    fn fall_back(&self, core: &Core, session: &str, wanted: String) -> Result<(), Gone> {
        self.journal.note(
            "model",
            json!({"session": session, "unavailable": wanted, "using": "default"}),
        );
        match self.configure(core, session, None) {
            Ok(()) => {
                let matched = Matched {
                    model: Some(wanted.clone()),
                    fell_back: true,
                };
                self.record(session, Some(&matched));
                self.set_gone(Some(wanted));
                Ok(())
            }
            Err(reason) if reason == "session_not_found" => Err(Gone),
            Err(_) => Ok(()),
        }
    }

    /// 调一次 `session.configure`，被拒的写一行记录，交回原因码。
    fn configure(&self, core: &Core, session: &str, model: Option<&str>) -> Result<(), String> {
        let params = json!({"session": session, "model": model});
        match core.call_within("session.configure", params, SET_WAIT) {
            Ok(_) => {
                self.journal
                    .note("model", json!({"session": session, "model": model}));
                Ok(())
            }
            Err(error) => {
                self.journal.note(
                    "core",
                    json!({"method": "session.configure", "reason": error.reason, "message": error.message}),
                );
                Err(error.reason.unwrap_or_default())
            }
        }
    }

    fn set_gone(&self, gone: Option<String>) {
        *self.gone.lock().unwrap_or_else(PoisonError::into_inner) = gone;
    }

    /// 这个会话的记录；没有记过、读不出来的是 `None`。
    fn matched(&self, session: &str) -> Option<Matched> {
        let entry = read(self.dir.as_deref()?).remove(session)?;
        let model = match entry.get("model")? {
            Value::Null => None,
            model => Some(model.as_str()?.to_string()),
        };
        Some(Matched {
            model,
            fell_back: entry["fell_back"] == true,
        })
    }

    /// 换掉（`None` 去掉）这个会话的记录。写不成的写一行记录：下次开会话再发一次。
    fn record(&self, session: &str, matched: Option<&Matched>) {
        let Some(dir) = self.dir.as_deref() else {
            return;
        };
        let mut all = read(dir);
        match matched {
            Some(matched) if matched.fell_back => all.insert(
                session.to_string(),
                json!({"model": matched.model, "fell_back": true}),
            ),
            Some(matched) => all.insert(session.to_string(), json!({"model": matched.model})),
            None => all.remove(session),
        };
        let temp = dir.join(format!("{FILE}.tmp"));
        let saved = std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::write(&temp, Value::Object(all).to_string()))
            .and_then(|()| std::fs::rename(&temp, dir.join(FILE)));
        if let Err(error) = saved {
            self.journal
                .note("model", json!({"save_error": error.to_string()}));
        }
    }
}

/// 整份记录；没有、坏了的当作空的。
fn read(dir: &Path) -> Map<String, Value> {
    std::fs::read_to_string(dir.join(FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default()
}

/// 选的 `wanted` 还在不在：那家供应商、那个模型池配着没有（核心只认到这一层，不查模型名）。查不成、超时的当作还在。
fn listed(core: &Core, wanted: &str) -> bool {
    let pool = wanted.strip_prefix('@');
    // 只问这一个：不写 `models` 的，核心会去拉每一家供应商的列表。
    let models = match pool {
        Some(_) => json!([]),
        None => json!([wanted]),
    };
    let Ok(answer) = core.call_within("model.list", json!({"models": models}), LOOK_WAIT) else {
        return true;
    };
    let (list, key, name) = match pool {
        Some(pool) => ("pools", "name", pool),
        None => (
            "providers",
            "id",
            wanted.split('/').next().unwrap_or(wanted),
        ),
    };
    let Some(list) = answer[list].as_array() else {
        return true;
    };
    // 人自己建的池空了也算不可用；三个固定的池空着时核心照默认的来，不算。
    list.iter().any(|one| {
        one[key] == name && (pool.is_none() || one["usable"] == true || one["fixed"] == true)
    })
}

/// 状态里那一句（`zh`、`en`、`ja`，别的当成 `en`）。
#[must_use]
pub fn unavailable_text(language: &str) -> &'static str {
    match language {
        "zh" => "选定的对话模型不可用，已改用默认的对话模型",
        "ja" => "選択した会話モデルが使えないため、既定の会話モデルを使っています",
        _ => "The chosen chat model is not available; the default chat model is used instead",
    }
}

#[cfg(test)]
pub(crate) mod tests;
