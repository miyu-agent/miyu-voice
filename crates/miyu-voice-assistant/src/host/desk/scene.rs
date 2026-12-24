//! 场景（施工 LV-9 第二节 `conversation.scene`）：别的包把一个 `live` 的场所会话交过来，宿主切过去、切回来。
//!
//! - 切过去以前先订阅那个会话；订阅不上就回错误，不切。
//! - 同一时刻只有一个场景：打开它的那个包再来算换会话，别的包来回 `busy`；只有打开它的那个包能关。
//! - 切过去以后，这个会话里（这个进程）还没有记过「回答是念出来的」就记一次（有要列的认识的人时跟着那一句，施工 LV-33 丁）。
//! - 切回来是重新打开宿主自己的会话（`venue.plugins`、`venue.session`、订阅）。
//! - 不再用的会话取消订阅。场景里的会话被删了（`session_not_found`），回到自己的会话，等那个包再交一个。
//!
//! 引擎那一头（打断正在跑的一轮、丢掉排着的句子、「对它说」关掉）由方法的那一头在这里切完以后做。

use miyu_ext::MethodError;
use serde_json::json;

use super::{Desk, Place, lock};

/// 一次打开、换、关掉场景。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneRequest {
    /// 真：切过去；假：切回宿主自己的会话。
    pub on: bool,
    /// 场所编号（平台是 `live`）。
    pub venue: String,
    /// 会话编号。
    pub session: String,
    /// 主人在这个场所里的身份。
    pub owner: String,
    /// 调用的一方在总线上提供的名字（推字幕用的事件）。
    pub notify: Option<String>,
    /// 调用的一方的包编号（人调的没有）。
    pub from: Option<String>,
    /// 念之前的禁词（施工 LV-14，已经照总线约定查过）。
    pub banned: Vec<String>,
    /// 开轮以前能给一张现在的画面（施工 LV-79）：经 `notify` 那个名字的 `look` 要。
    pub look: bool,
}

/// 现在的场景。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scene {
    /// 场所编号。
    pub venue: String,
    /// 会话编号。
    pub session: String,
    /// 主人在这个场所里的身份。
    pub owner: String,
    /// 推字幕用的事件给谁。
    pub notify: Option<String>,
    /// 打开它的包。
    pub from: Option<String>,
    /// 念之前的禁词有几个（去掉空的以后；不留词本身，施工 LV-14）。
    pub banned: usize,
}

impl Desk {
    /// 照 `request` 打开、换、关掉场景。
    pub(super) fn scene(&mut self, request: SceneRequest) -> Result<(), MethodError> {
        let current = lock(&self.shared.scene).clone();
        if let Some(current) = &current
            && current.from != request.from
        {
            return Err(MethodError::new(
                "busy",
                "Another package has the conversation in its scene.",
            ));
        }
        if !request.on {
            let Some(current) = current else {
                return Ok(());
            };
            *lock(&self.shared.scene) = None;
            self.in_scene(false, false);
            let opened = self.open();
            self.unsubscribe(&current.session);
            self.journal.note("scene", json!({"off": current.venue}));
            return opened.map_err(|why| MethodError::new("open_failed", why));
        }
        let subscribed = self
            .call(
                "subscribe",
                json!({"stream": "events", "session": request.session}),
            )
            .map_err(|error| {
                let code = error
                    .reason
                    .clone()
                    .unwrap_or_else(|| "subscribe_failed".to_string());
                MethodError::new(&code, error.message)
            })?;
        let old = lock(&self.shared.session).clone();
        if let Some(old) = old.filter(|old| *old != request.session) {
            self.unsubscribe(&old);
        }
        *lock(&self.shared.persona) = subscribed["persona"].as_str().map(str::to_string);
        let place = Place {
            venue: request.venue.clone(),
            owner: request.owner.clone(),
            prefix: "live".to_string(),
        };
        self.switch(place, &request.session);
        // 没给名字的没处要。
        self.in_scene(true, request.look && request.notify.is_some());
        *lock(&self.shared.scene) = Some(Scene {
            venue: request.venue.clone(),
            session: request.session.clone(),
            owner: request.owner,
            notify: request.notify,
            from: request.from,
            banned: voice_engine::Banned::new(&request.banned).len(),
        });
        if !self.noted.contains(&request.session) {
            let facts = self.intro(&request.session);
            let _ = self.note_standing(&request.session, &facts);
            self.noted(&request.session);
        }
        self.journal.note(
            "scene",
            json!({"on": request.venue, "session": request.session}),
        );
        Ok(())
    }

    /// 告诉在写的回答在不在场景里（一条回答只念头一段，施工 LV-81）、场景给不给得了画面（施工 LV-79）。
    fn in_scene(&self, on: bool, look: bool) {
        let mut writing = lock(&self.shared.writing);
        writing.set_brief(on);
        writing.set_look(look);
    }

    /// 场景里的会话没了：回到自己的会话。
    pub(super) fn lost_scene(&mut self) {
        let lost = lock(&self.shared.scene).take();
        self.in_scene(false, false);
        // 场景没了，禁词跟着作废（施工 LV-14），一条回答又整条念（施工 LV-81）。
        if let Some(unban) = self.shared.unban.get() {
            unban();
        }
        self.journal
            .note("scene", json!({"lost": lost.map(|scene| scene.venue)}));
        let _ = self.open();
    }

    pub(super) fn unsubscribe(&self, session: &str) {
        let _ = self.call(
            "unsubscribe",
            json!({"stream": "events", "session": session}),
        );
    }
}
