//! 给模型看的字（施工 LV-5 第二节丙）：只有这几句，一个词都不改、不加；每一处记在 `docs/prompt-ledger.md`。
//!
//! 每一轮的「当前情况」外面都包着 `<turn-note>`（施工 LV-82）：核心把它接在最后一条消息后面，不带标记的看起来就像又来了一条
//! 消息；编下一轮的时候照抄了它，核心也认得出来。回文字的一轮不带：回哪几条由「只回这几条」写明。
//!
//! AI 的名字不在这里：「当前情况」里的 `<name>` 是说话人的写法（登记的名字、`#编号`、认不出的 `?`），不是 AI。

use voice_engine::Heard;
use voice_floor::{Reason, Start};

use crate::host::people::Person;

pub mod since;

/// 建会话时记一次（`session.note`）。
pub const INTRO: &str = "Replies in this session are spoken aloud through text-to-speech; listeners hear them and do not see text. Several people may speak. Each line carries the speaker's name; a name ending in ? is uncertain, and # followed by a number is a voice that has not been named. Speech is transcribed by a recognizer and may contain wrong words.";

/// 当前情况：有人对它说话。`{name}` 是说话人。
const ADDRESSED: &str = "{name} just spoke to you.";
/// 当前情况：场景里，AI 刚说完有人接着说了话，没有叫它的名字、也没有按键（施工 LV-84）。`{name}` 是说话人。
const RIGHT_AFTER: &str = "{name} spoke right after you did, perhaps to the viewers and not to you. Calling stay_silent keeps you silent this turn.";
/// 当前情况：普通的文字，从最早那一条交来以后有人说过话（施工 LV-70，LV-82 换了一句）。
const SPOKEN_SINCE: &str = "People have spoken since these messages were sent. Calling stay_silent keeps you silent this turn.";
/// 当前情况：不确定是对谁说的。
const UNSURE: &str = "It is unclear whether the last speech was meant for you. Calling stay_silent keeps you silent this turn.";
/// 当前情况：说到一半被人打断，那个人说了话，不是对它说的（施工 LV-76）。
const CUT_OFF: &str = "You were cut off before you finished, and people have spoken since. Calling stay_silent keeps you silent this turn.";
/// 当前情况：安静了很久。`{n}` 是秒数。
const SILENCE: &str =
    "Nobody has spoken for {n} seconds. Calling stay_silent keeps you silent this turn.";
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

/// 「只回这几条」（施工 LV-43）：开轮时带的一块事实（kind `another-line`），`{msgs}` 照先后写 `msg=<平台编号>`、用 `, ` 隔开。
/// 原文照 im 仓库的 `im/data/facts/another-line.txt`，一字不改。
pub const ANOTHER_LINE: &str = "<another-line>You are replying to {msgs} only. Other messages are handled separately.</another-line>";

/// 「只回这几条」那块事实的 kind（照 im 的 `crates/miyu-im/src/core/route/lanes.rs`）。
pub const ANOTHER_LINE_KIND: &str = "another-line";

/// 工具 `stay_silent` 的说明。
pub const STAY_SILENT: &str = "Stay silent this turn.";

/// 这一轮的「当前情况」：`speaker` 是这一轮回的最后一行的说话人（第 1 种用），`words` 是补上名字要说到的词（这一步没有文字
/// 参与者，交来的是空的）。补上名字却没有词的交回 `None`，不写半句。
#[must_use]
pub fn tail(start: &Start, speaker: Option<&str>, words: &[String]) -> Option<String> {
    match start.reason {
        Reason::Addressed => Some(named(ADDRESSED, speaker)),
        Reason::Unsure => Some(note(UNSURE)),
        Reason::CutOff => Some(note(CUT_OFF)),
        Reason::Silence => {
            // 安静的时长由场控给（施工 LV-11）：离人声、AI 的声音、文字、起来或者换会话里最晚的那个；不足一秒的舍掉。
            let quiet = start.situation.quiet;
            Some(note(&SILENCE.replace("{n}", &(quiet / 1000).to_string())))
        }
        Reason::Thanks => {
            (!words.is_empty()).then(|| note(&THANKS.replace("{words}", &plain(&words.join(", ")))))
        }
        // 文字的、主人的单位（施工 LV-43）播的是写好了的话，不开轮；写的时候那一句见 [`spoken_since`]。
        Reason::Paid | Reason::Named | Reason::Plain | Reason::Owner => None,
    }
}

/// 场景里，这一轮回的话都只是接着 AI 说的（施工 LV-84）：代替「有人对它说话」那一句，`speaker` 照 [`tail`]。
#[must_use]
pub fn right_after(speaker: Option<&str>) -> String {
    named(RIGHT_AFTER, speaker)
}

/// 「只回这几条」那一块：`msgs` 是这一轮回的几条的平台编号（照先后）；一条都没有交回 `None`（不带这块事实）。
#[must_use]
pub fn another_line(msgs: &[String]) -> Option<String> {
    let ids: Vec<String> = msgs
        .iter()
        .filter(|msg| !msg.is_empty())
        .map(|msg| format!("msg={msg}"))
        .collect();
    (!ids.is_empty()).then(|| ANOTHER_LINE.replace("{msgs}", &ids.join(", ")))
}

/// 回文字的一轮的「当前情况」：平常没有；普通的，从最早那一条交来以后有人说过话的（施工 LV-70）是这一句。
#[must_use]
pub fn spoken_since() -> String {
    note(SPOKEN_SINCE)
}

/// 带说话人的一句；不知道是谁的写 `?`。
fn named(text: &str, speaker: Option<&str>) -> String {
    note(&text.replace("{name}", &plain(speaker.unwrap_or("?"))))
}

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
