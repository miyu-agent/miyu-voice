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

/// 说到一半没说完，下一轮以前记一次，三样事实写在一起：是被打断的还是让它停的、听到了哪里、哪几句没念。
const INTERRUPTED: &str = "You were interrupted while speaking.";
const STOPPED: &str = "You were told to stop.";
/// `{heard}` 是听到的最后一截。
const HEARD: &str = "Your reply was heard up to {heard}.";
const NOTHING: &str = "None of your reply was heard.";
/// `{sentences}` 是没念的几句，被停的那一句是没念到的后半截。
const REST: &str = "Not spoken: {sentences}.";
/// 还没写出来就断了的。
const CUT_OFF: &str = "The rest was not spoken.";
/// 被打断以后怎么做都行，让它停的不写。
const WAYS: &str = "Changing it, going on with it and dropping it are all fine.";

/// 写好了，因为有人说话没念（重新想、作废）：没有人听到，还要不要说看后来说了什么。照说、改、不说都由它定。
const UNSAID: &str = "Nobody heard these sentences you prepared: {sentences}. Whether they still fit depends on what was said since: a message someone else answered is finished, one that nobody answered is still open.";
/// 念之前拦下的、合成不出来的：只写事实，不写还开着，拦下的那几句不该再说。
const LOST: &str = "These sentences were prepared but not spoken: {sentences}.";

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

/// 说到一半没说完：听到的是最后念完的一句，加上停在半句上的那一截；`unsaid` 是一个字都没念的几句。
#[must_use]
pub fn interrupted(heard: &Heard, unsaid: &[String]) -> String {
    let last = heard.done.last().map_or("", String::as_str);
    let cut = heard.cut.as_deref().unwrap_or("");
    let said = format!("{last}{cut}");
    let is_heard = !said.trim().is_empty();
    let rest = Some(&heard.rest).filter(|rest| !rest.is_empty());
    let rest: Vec<String> = rest.into_iter().chain(unsaid).cloned().collect();
    let mut text = vec![if heard.stopped { STOPPED } else { INTERRUPTED }.to_string()];
    text.push(if is_heard {
        HEARD.replace("{heard}", &quoted(&[said]))
    } else {
        NOTHING.to_string()
    });
    if !rest.is_empty() {
        text.push(REST.replace("{sentences}", &quoted(&rest)));
    } else if is_heard {
        text.push(CUT_OFF.to_string());
    }
    if !heard.stopped {
        text.push(WAYS.to_string());
    }
    text.join(" ")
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

/// 有人说话才没念的那几句：每句加引号，空格隔开。
#[must_use]
pub fn unsaid(texts: &[String]) -> String {
    UNSAID.replace("{sentences}", &quoted(texts))
}

/// 念不出来的那几句，写法同上。
#[must_use]
pub fn lost(texts: &[String]) -> String {
    LOST.replace("{sentences}", &quoted(texts))
}

fn quoted(texts: &[String]) -> String {
    let quoted = texts.iter().map(|text| format!("\u{201c}{text}\u{201d}"));
    quoted.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests;
