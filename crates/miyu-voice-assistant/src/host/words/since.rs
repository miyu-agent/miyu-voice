//! 每一轮的「当前情况」（施工 LV-91 第 5 节，替下按原因分的那几句）：上次开口以后新来了什么、是哪几条。
//!
//! 外面开的那一轮不写，开它的那一条核心自己会给它看；那一条没回成、下一轮再交给它的时候才写在这里。

use super::{THANKS, note, plain};

/// 核心的 `session.respond` 收的 `tail` 最长多少字节；超过的整次不收。
const TAIL_MAX: usize = 2 * 1024;

const SINCE: &str = "New since your last turn: {items}.";
const STAY: &str = "Calling stay_silent keeps you silent this turn.";
/// 又交给它的几条（`voice-turn` 规则 2、7）：不是新来的，它写过回答，只是念了一半被打断，或者没念就重新想了。写好的是哪几句、
/// 念到了哪里，会话里另记着（[`super::unsaid`]、[`super::interrupted`]），这里只写那一次回的是哪几条。
const UNHEARD: &str = "You wrote a reply to {items}, but nobody heard a full sentence of it.";
/// 有弹幕的时候：别人答过的不用它管，只答了一部分的也一样。写在 [`ONCE`] 前面，免得它为了不漏又去补一遍。
const ANSWERED: &str = "Chat messages someone else has answered, even in part, are finished; nothing is said about them.";
/// 有弹幕、又不止一条的时候：开口以后这几条都算回过了（`voice-turn` 规则 3），漏掉的不会再交给它，这件事只有这里写着。
const ONCE: &str =
    "Once a reply of yours is spoken, the other ones it leaves out are not handed to you again.";
const NAMED: &str = "Your name was called in {msgs}.";
const PRESSED: &str = "The talk key was pressed before {msgs}.";

/// 一条是什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 人说的一句话。
    Spoken,
    /// 主人在网页、终端里打的字。
    Typed,
    /// 弹幕。
    Chat,
    /// 礼物、付费的。
    Paid,
    /// 子代理的一份回报。
    Report,
}

impl Kind {
    /// 照写出来的先后；一条的说法、几条的说法。
    const ALL: [(Kind, &str, &str); 5] = [
        (Kind::Spoken, "spoken line", "spoken lines"),
        (Kind::Typed, "typed message", "typed messages"),
        (Kind::Chat, "chat message", "chat messages"),
        (Kind::Paid, "gift or paid message", "gift or paid messages"),
        (
            Kind::Report,
            "report from a subagent",
            "reports from subagents",
        ),
    ];
}

/// 这一轮交给它的一条。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    /// 平台编号，和会话里它那一行写的一样；没有的（打的字、回报）是空的。
    pub msg: String,
    /// 叫了 AI 的名字。
    pub named: bool,
    /// 按了「对它说」以后的第一句。
    pub pressed: bool,
    /// 上一次回它的话一整句都没有人听到：念了一半被打断，或者写好了没念。
    pub unheard: bool,
    /// 来了多久（秒）。
    pub waited: u64,
}

/// 放不下的时候省掉多少。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Brief {
    /// 编号都写。
    No,
    /// 弹幕只写条数和第一条的编号。
    Chat,
    /// 每一种都这样，叫名字、按键只写最后一条。
    All,
}

/// 这一轮的「当前情况」：`items` 照会话里的先后，`names` 是上一次没念到、要补的名字，`silent` 是它能不能调 `stay_silent`
/// （唤醒词对话不能）。一条都没有的交回 `None`。
#[must_use]
pub fn since(items: &[Item], names: &[String], silent: bool) -> Option<String> {
    if items.is_empty() {
        return None;
    }
    let briefs = [Brief::No, Brief::Chat, Brief::All].map(|brief| (brief, names.len()));
    // 还放不下的，要补的名字从后往前省。
    let fewer = (0..names.len()).rev().map(|many| (Brief::All, many));
    briefs
        .into_iter()
        .chain(fewer)
        .map(|(brief, many)| write(items, &names[..many], silent, brief))
        .find(|text| text.len() <= TAIL_MAX)
}

fn write(items: &[Item], names: &[String], silent: bool, brief: Brief) -> String {
    let mut text = Vec::new();
    for (sentence, unheard) in [(SINCE, false), (UNHEARD, true)] {
        let of: Vec<&Item> = items.iter().filter(|one| one.unheard == unheard).collect();
        if !of.is_empty() {
            // 不止一条的时候，弹幕各写来了多久。
            let ages = items.len() > 1;
            text.push(sentence.replace("{items}", &counted(&of, ages, brief)));
        }
    }
    // 有付费的一定要回，不提可以不说。
    if silent && items.iter().all(|item| item.kind != Kind::Paid) {
        text.push(STAY.to_string());
    }
    if items.iter().any(|item| item.kind == Kind::Chat) {
        text.push(ANSWERED.to_string());
        if items.len() > 1 {
            text.push(ONCE.to_string());
        }
    }
    for (sentence, its) in [
        (NAMED, (|item| item.named) as fn(&Item) -> bool),
        (PRESSED, |item| item.pressed),
    ] {
        let mut of: Vec<&Item> = items.iter().filter(|item| its(item)).collect();
        if brief == Brief::All {
            of.drain(..of.len().saturating_sub(1));
        }
        if let Some(msgs) = msgs(&of) {
            text.push(sentence.replace("{msgs}", &msgs));
        }
    }
    if !names.is_empty() {
        text.push(THANKS.replace("{words}", &plain(&names.join(", "))));
    }
    note(&text.join(" "))
}

/// 各种各几条、是哪几条：`1 spoken line (msg=a-12) and 2 chat messages (msg=101, 102)`。
fn counted(items: &[&Item], ages: bool, brief: Brief) -> String {
    let parts = Kind::ALL.iter().filter_map(|(kind, one, many)| {
        let of = items.iter().filter(|item| item.kind == *kind);
        let of: Vec<&Item> = of.copied().collect();
        let what = if of.len() == 1 { one } else { many };
        let short = brief == Brief::All || (brief == Brief::Chat && *kind == Kind::Chat);
        let ages = ages && *kind == Kind::Chat;
        (!of.is_empty()).then(|| format!("{} {what}{}", of.len(), which(&of, short, ages)))
    });
    list(&parts.collect::<Vec<_>>())
}

/// 条数后面写的是哪几条；都没有编号的不写。
fn which(of: &[&Item], short: bool, ages: bool) -> String {
    match listed(&of[..if short { 1 } else { of.len() }], ages && !short) {
        Some(first) if short && of.len() > 1 => format!(" from {first} on"),
        Some(msgs) => format!(" ({msgs})"),
        None => String::new(),
    }
}

/// `msg=a-12, a-13`；都没有编号的没有。
fn msgs(of: &[&Item]) -> Option<String> {
    listed(of, false)
}

/// 同上；`ages` 是每条后面写来了多久：`msg=101 sent 76 s ago, 102 sent 3 s ago`。
fn listed(of: &[&Item], ages: bool) -> Option<String> {
    let of = of.iter().filter(|item| !item.msg.is_empty());
    let msgs: Vec<String> = of
        .map(|item| {
            let msg = plain(&item.msg);
            if ages {
                format!("{msg} sent {} s ago", item.waited)
            } else {
                msg
            }
        })
        .collect();
    (!msgs.is_empty()).then(|| format!("msg={}", msgs.join(", ")))
}

/// `甲, 乙 and 丙`。
fn list(parts: &[String]) -> String {
    match parts {
        [some @ .., last] if !some.is_empty() => format!("{} and {last}", some.join(", ")),
        _ => parts.concat(),
    }
}

#[cfg(test)]
mod tests;
