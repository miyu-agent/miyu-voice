//! 宿主自己的场所（施工 LV-55）：试用包是群 `talk:local`，语音助手是主人私聊 `voice:local`（原来的语音会话原样接着用）。
//! 场景（别的包交来的会话，例如直播间）不归这里管，照场景给的。

use serde_json::{Value, json};

use crate::host::words;

/// 宿主自己的场所和它的几样规矩。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    /// 场所编号。
    pub venue: String,
    /// 主人在这个平台上的身份，同清单 `[connection] owner`。
    pub owner: String,
    /// 平台：别人的身份是 `<平台>:<写法>`。
    pub platform: String,
    /// 主人私聊（语音助手的 `voice:local`）：只有主人一个对方，听到的每一句都照主人记（私聊的消息不带说话人的名字，认人只在
    /// 引擎里用）；不是私聊的是群，沙盒关掉。
    pub private: bool,
    /// 新造的私聊会话头一回记的「这一场是念出来的」；群照 [`words::INTRO`] 加认识的人那一句。
    pub spoken: Option<String>,
    /// `stay_silent` 挂的场所插件：场景里也开它（`conversation.scene` 交回给场景的调用方）。
    pub silent_plugin: String,
    /// 自己的场所开着的场所插件（`venue.plugins`，整份替换）。
    pub plugins: Vec<String>,
}

impl Home {
    /// 一个群场所（宿主自己的测试用；场所、身份的写法照原来试用包的 `talk:local`，施工 LV-55 删了试用包）：沙盒关掉，记 INTRO 和
    /// 认识的人，`stay_silent` 挂语音助手的插件。
    #[must_use]
    pub fn group() -> Home {
        Home {
            venue: "talk:local".to_string(),
            owner: "talk:owner".to_string(),
            platform: "talk".to_string(),
            private: false,
            spoken: None,
            silent_plugin: "voice-assistant-silent".to_string(),
            plugins: vec!["voice-assistant-silent".to_string()],
        }
    }

    /// `venue.session` 的参数（不带人格、预设）。
    #[must_use]
    pub fn session_params(&self) -> Value {
        if self.private {
            json!({"venue": self.venue, "kind": "private", "peer": self.owner, "images": false})
        } else {
            json!({"venue": self.venue, "kind": "group", "images": false, "sandbox": false})
        }
    }

    /// 自己的会话新造（或者清空、压缩）以后记的几块事实。`people` 是认识的人那一句（群里才记）。
    #[must_use]
    pub fn intro(&self, people: Option<String>) -> Value {
        match &self.spoken {
            Some(text) => json!([{"kind": "voice", "text": text}]),
            None => group_intro(people),
        }
    }
}

impl Default for Home {
    fn default() -> Home {
        Home::group()
    }
}

/// 群（宿主的群场所、场景）里记的：「回答是念出来的」，有要列的认识的人时再加那一句（kind `people`，施工 LV-33 丁）。
#[must_use]
pub fn group_intro(people: Option<String>) -> Value {
    let mut facts = vec![json!({"kind": "voice", "text": words::INTRO})];
    if let Some(people) = people {
        facts.push(json!({"kind": "people", "text": people}));
    }
    Value::Array(facts)
}

#[cfg(test)]
mod tests;
