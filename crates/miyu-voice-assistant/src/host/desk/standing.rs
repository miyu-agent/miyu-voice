//! 宿主自己的场所怎么开、换人格和预设、照设置设对话模型（施工 LV-65，[`crate::host::model`]）、开会话时记的说明（施工 LV-55，从
//! `desk.rs` 挪出来），说明怎么常驻（接核心 KF-1）。
//!
//! 核心 KF-1 起 `session.note` 的每块事实可以带 `keep: true`：压缩、清空以后核心自己补回来（自动压缩当场补，不会晚一步、不会两份）。
//! 以前的核心（例如 2026.12.2）不认这一格，整条回 `bad_params`（参数照 `deny_unknown_fields` 收）。所以：
//!
//! 1. 头一回记说明带 `keep`；核心收了，记下「核心认常驻」，这个会话以后清空、压缩不再自己补（[`Desk::kept`]）；
//! 2. 核心回 `bad_params` 的，去掉 `keep` 照原样再记一次，记下「核心不认」，以后都不带，清空、压缩以后照 LV-51、LV-53 自己补；
//! 3. 推给场景的 `cleared` 事件两种核心都照旧推（直播包那一头还靠它）；
//! 4. 认识的人改了：核心认常驻的，在现在的群会话（场景、试用包的群）里用同一个 `kind` 再记一块带 `keep` 的人名那一句，当场换掉；
//!    不认的照 LV-33，等下一个新会话。

use serde_json::{Value, json};

use super::{Desk, Place, lock};
use crate::host::home::group_intro;

/// 带 `keep` 记过说明的会话最多记几个（够用：场景、自己的会话来回换）。
const KEPT_MAX: usize = 64;

impl Desk {
    /// 换人格、预设（施工 LV-55）：记下，`fresh` 的另开一个新会话换上（原来的退订）；在场景里的只记下，回到自己的会话时照新的找。
    pub(super) fn choose(&mut self, persona: String, preset: String, fresh: bool) {
        self.persona = persona;
        self.preset = preset;
        if !fresh || lock(&self.shared.scene).is_some() {
            return;
        }
        let old = lock(&self.shared.session).clone();
        match self.open_with(true) {
            Ok(()) => {
                let now = lock(&self.shared.session).clone();
                if let Some(old) = old.filter(|old| Some(old) != now.as_ref()) {
                    self.unsubscribe(&old);
                }
            }
            Err(why) => self.journal.note("open", json!({"error": why})),
        }
    }

    /// 设置里的对话模型改了（施工 LV-65）：自己的会话当场照新的设，不另开会话。在场景里的不动（那个会话归交来场景的包管），
    /// 还没开成的也不动：下一次开自己的会话时照记录对。会话没有了的照现有的路子重开，重开时照新的设。
    pub(super) fn model_changed(&mut self) {
        if lock(&self.shared.scene).is_some() {
            return;
        }
        let Some(session) = lock(&self.shared.session).clone() else {
            return;
        };
        if self.shared.model.changed(&self.core, &session).is_err()
            && let Err(why) = self.open()
        {
            self.journal.note("open", json!({"error": why}));
        }
    }

    /// 打开宿主自己的场所的会话，`fresh` 的不找回、另开一个。
    pub(super) fn open_with(&mut self, fresh: bool) -> Result<(), String> {
        let home = self.shared.home.clone();
        let plugins = lock(&self.shared.plugins)
            .clone()
            .unwrap_or_else(|| home.plugins.clone());
        let _ = self.call("venue.plugins", json!({"venue": home.venue, "on": plugins}));
        let mut params = home.session_params();
        if fresh {
            params["fresh"] = true.into();
        }
        if !self.persona.is_empty() {
            params["persona"] = self.persona.clone().into();
        }
        if !self.preset.is_empty() {
            params["preset"] = self.preset.clone().into();
        }
        let opened = self
            .call("venue.session", params)
            .map_err(|error| format!("venue.session: {error}"))?;
        let session = opened["session"].as_str().unwrap_or_default().to_string();
        let created = opened["created"] == true;
        let look = self.shared.model.opened(&self.core, &session, created);
        if created {
            let facts = self.intro(&session);
            self.note_standing(&session, &facts)
                .map_err(|error| format!("session.note: {error}"))?;
            self.noted(&session);
        }
        let subscribed = self
            .call("subscribe", json!({"stream": "events", "session": session}))
            .map_err(|error| format!("subscribe: {error}"))?;
        *lock(&self.shared.persona) = subscribed["persona"].as_str().map(str::to_string);
        self.switch(Place::home(&home), &session);
        self.journal.note("open", json!({"session": session}));
        // 会话已经能用了再看，不拖慢开会话。
        if look {
            self.shared.model.check(&self.core, &session);
        }
        Ok(())
    }

    /// 新会话里头一回记的几块事实（施工 LV-55：照场所）：宿主自己的场所照 [`crate::host::home::Home::intro`]；场景（群）是「回答是念出来的」，有要列的
    /// 认识的人时再加那一句（kind `people`，施工 LV-33 丁）。
    pub(super) fn intro(&self, session: &str) -> Value {
        let people = lock(&self.shared.people).clone();
        let in_scene = lock(&self.shared.scene)
            .as_ref()
            .is_some_and(|scene| scene.session == session);
        if in_scene {
            group_intro(people)
        } else {
            self.shared.home.intro(people)
        }
    }

    /// 记一批要一直守的说明（照 [`Desk::keep`] 带不带 `keep`，见模块的说明）。
    ///
    /// # Errors
    ///
    /// 核心拒了（去掉 `keep` 再记一次还拒的）。
    pub(super) fn note_standing(
        &mut self,
        session: &str,
        facts: &Value,
    ) -> Result<Value, miyu_ext::CoreError> {
        if self.keep == Some(false) {
            return self.call("session.note", json!({"session": session, "facts": facts}));
        }
        let mut kept = facts.clone();
        for fact in kept.as_array_mut().into_iter().flatten() {
            fact["keep"] = true.into();
        }
        match self.call("session.note", json!({"session": session, "facts": kept})) {
            Ok(answer) => {
                self.keep = Some(true);
                self.kept.push_back(session.to_string());
                while self.kept.len() > KEPT_MAX {
                    self.kept.pop_front();
                }
                Ok(answer)
            }
            Err(error) if error.reason.as_deref() == Some("bad_params") => {
                self.keep = Some(false);
                self.journal.note("keep", json!({"supported": false}));
                self.call("session.note", json!({"session": session, "facts": facts}))
            }
            Err(error) => Err(error),
        }
    }

    /// 这个会话的说明核心自己补（带 `keep` 记过的）：清空、压缩以后不用再记。
    pub(super) fn kept(&self, session: &str) -> bool {
        self.keep == Some(true) && self.kept.iter().any(|kept| kept == session)
    }

    /// 认识的人改了：核心认常驻的，现在的群会话里人名那一句当场换掉；私聊（语音助手自己的会话）不记人名。
    pub(super) fn people_changed(&mut self) {
        if self.keep != Some(true) {
            return;
        }
        let Some(session) = lock(&self.shared.session).clone() else {
            return;
        };
        let private = self.shared.home.private && self.place.venue == self.shared.home.venue;
        let people = lock(&self.shared.people).clone();
        if private || !self.kept(&session) {
            return;
        }
        if let Some(people) = people {
            let facts = json!([{"kind": "people", "text": people}]);
            if let Err(error) = self.note_standing(&session, &facts) {
                self.journal
                    .note("people", json!({"note_error": error.to_string()}));
            }
        }
    }
}
