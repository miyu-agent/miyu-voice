//! 她自己结束这一场对话（施工 VO-51，项目主人 12-02：「我和 AI 说没他的事情了，它没法自己主动结束这次监听」）：工具
//! `end_conversation`，只在语音场所 `voice:local` 里给（场所插件 [`PLUGIN`]，`venue.plugins` 在开会话时报，见
//! [`crate::conversation`]）。调了以后这一轮说的照样念完，念完不开追问窗口，回到只等唤醒词；结束的时候同自己结束的一样弹
//! 「对话结束」。结果带 `end_turn`：道别的话写在调它之前。给模型看的字写英文短句，记在 `docs/prompt-ledger.md`。

use std::sync::Arc;
use std::sync::atomic::Ordering;

use miyu_ext::{Reply, Tool};
use serde_json::json;

use crate::capture::Switches;
use crate::conversation::Conversation;

/// 工具名。
pub const NAME: &str = "end_conversation";
/// 场所插件的名字：只有语音场所打开它。
pub const PLUGIN: &str = "voice-assistant";

/// 工具说明：三句，记在 `docs/prompt-ledger.md`。
pub const DESCRIPTION: &str = "End this voice conversation: after your reply is read aloud, you stop listening until the wake word. Use it when the person is done, such as saying they need nothing more. It ends your turn.";

/// 结果：结束了。
const ENDED: &str = "Conversation ended.";
/// 报错：不是助手正在听的那个会话。
const NOT_LISTENING: &str = "Not listening in this session.";

/// 工具的规格：没有参数；只给私聊这一种场所（语音场所是主人的私聊），再由场所插件收到语音场所。
#[must_use]
pub fn spec() -> Tool {
    Tool::new(NAME, DESCRIPTION)
        .schema(json!({"type": "object", "properties": {}}))
        .access("venue")
        .venues(&["private"])
        .plugin(PLUGIN)
        .display_name(json!({"zh": "结束对话", "en": "End conversation", "ja": "会話を終える"}))
}

/// 办一次：这一场对话念完就结束，唤醒以后等下一句的那一段也收掉。
pub fn call(conversation: Option<Arc<Conversation>>, switches: &Switches, session: &str) -> Reply {
    if !conversation.is_some_and(|conversation| conversation.finish(session)) {
        return Reply::failed(NOT_LISTENING);
    }
    switches.ended.store(true, Ordering::SeqCst);
    Reply::text(ENDED).end_turn()
}
