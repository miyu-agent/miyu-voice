//! 给模型看的字（施工 LV-5 第二节丙）：只有这几句，一个词都不改、不加；每一处记在 `docs/prompt-ledger.md`。
//!
//! 每一轮的「当前情况」外面都包着 `<turn-note>`（施工 LV-82）：核心把它接在最后一条消息后面，不带标记的看起来就像又来了一条
//! 消息；编下一轮的时候照抄了它，核心也认得出来。那一句怎么写在 [`since`]。

use voice_engine::Heard;

use crate::host::people::Person;

pub mod since;

/// 建会话时记一次（`session.note`）。
pub const INTRO: &str = "Replies in this session are spoken aloud through text-to-speech; listeners hear them and do not see text. Several people may speak. Each line carries the speaker's name; a name ending in ? is uncertain, and # followed by a number is a voice that has not been named. Speech is transcribed by a recognizer and may contain wrong words.";

/// 当前情况：补上名字。`{words}` 是没说到的词。
const THANKS: &str =
    "Your last reply did not say the name of the sender of a gift or paid message: {words}.";

/// 打断以后记一次：语音助手 `INTERRUPTED_FACT` 的原文（`crates/miyu-voice-assistant/src/conversation.rs`），`{heard}` 换成
/// 听到的最后一截。
const INTERRUPTED: &str = "The person cut in while you were speaking. They heard your reply up to: {heard} The rest was not read aloud.";

/// 没说出来的句子。
const UNSAID: &str = "These sentences were prepared but not spoken: {sentences}";

/// 认识的人（施工 LV-33 丁）：有人写了描述（或者标着主人）时，建会话时跟着 [`INTRO`] 记一次（`session.note`，kind
/// `people`）。`{people}` 见 [`people`]。
pub const PEOPLE: &str =
    "Some of the people here have their voices enrolled, with a note about each: {people}";

/// 工具 `stay_silent` 的说明。
pub const STAY_SILENT: &str = "Stay silent this turn.";

/// 包上「当前情况」的标记（施工 LV-82）。
fn note(text: &str) -> String {
    format!("<turn-note>{text}</turn-note>")
}

/// 外面来的字（名字、致谢的词）放进标记以前：尖括号换成全角的，免得里头写了一个收尾的标记。
fn plain(text: &str) -> String {
    text.replace('<', "＜").replace('>', "＞")
}

/// 打断以后记的那一句：听到的最后一截是完整播完的最后一句，后面接上被停的那一句播到的地方；什么都没听到的写 `nothing.`
/// （同语音助手）。
#[must_use]
pub fn interrupted(heard: &Heard) -> String {
    let last = heard.done.last().map_or("", String::as_str);
    let cut = heard.cut.as_deref().unwrap_or("");
    let said = format!("{last}{cut}");
    let heard = if said.trim().is_empty() {
        "nothing.".to_string()
    } else {
        format!("\u{201c}{said}\u{201d}")
    };
    INTERRUPTED.replace("{heard}", &heard)
}

/// 认识的人那一句：有描述的人一人一段（`{名字}: {描述}`），标着主人的名字后面加 ` (owner)`，标着主人但没有描述的写成
/// `{名字} (owner)`；用 `; ` 隔开。没有描述的普通人不列；一个要列的人都没有时交回 `None`。名字、描述转成一行。
#[must_use]
pub fn people(list: &[Person]) -> Option<String> {
    let parts: Vec<String> = list
        .iter()
        .filter_map(|person| {
            let name = one_line(&person.name);
            let note = one_line(&person.note);
            let who = if person.owner {
                format!("{name} (owner)")
            } else {
                name
            };
            match (note.is_empty(), person.owner) {
                (false, _) => Some(format!("{who}: {note}")),
                (true, true) => Some(who),
                (true, false) => None,
            }
        })
        .collect();
    (!parts.is_empty()).then(|| PEOPLE.replace("{people}", &parts.join("; ")))
}

/// 人写的字转成一行：换行、制表符和别的控制字符、连着的空白都换成一个空格，去掉两头的空白。
#[must_use]
pub fn one_line(text: &str) -> String {
    text.split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// 没说出来的那几句：每句加引号，空格隔开。
#[must_use]
pub fn unsaid(texts: &[String]) -> String {
    let quoted: Vec<String> = texts
        .iter()
        .map(|text| format!("\u{201c}{text}\u{201d}"))
        .collect();
    UNSAID.replace("{sentences}", &quoted.join(" "))
}

#[cfg(test)]
mod tests;
