//! 每一轮的「当前情况」（施工 LV-91 第 5 节，替下按原因分的那几句；还没有接上）：上次开口以后新来了什么、是哪几条。
//!
//! 外面开的那一轮不写，开它的那一条核心自己会给它看；那一条没回成、下一轮再交给它的时候才写在这里。

use super::{THANKS, note, plain};

/// 核心的 `session.respond` 收的 `tail` 最长多少字节；超过的整次不收。
const TAIL_MAX: usize = 2 * 1024;

const SINCE: &str = "New since your last turn: {items}.";
const STAY: &str = "Calling stay_silent keeps you silent this turn.";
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
    let parts: Vec<String> = Kind::ALL
        .iter()
        .filter_map(|(kind, one, many)| {
            let of: Vec<&Item> = items.iter().filter(|item| item.kind == *kind).collect();
            let what = if of.len() == 1 { one } else { many };
            let short = brief == Brief::All || (brief == Brief::Chat && *kind == Kind::Chat);
            (!of.is_empty()).then(|| format!("{} {what}{}", of.len(), which(&of, short)))
        })
        .collect();
    let mut text = vec![SINCE.replace("{items}", &list(&parts))];
    // 有付费的一定要回，不提可以不说。
    if silent && items.iter().all(|item| item.kind != Kind::Paid) {
        text.push(STAY.to_string());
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

/// 条数后面写的是哪几条；都没有编号的不写。
fn which(of: &[&Item], short: bool) -> String {
    match msgs(&of[..if short { 1 } else { of.len() }]) {
        Some(first) if short && of.len() > 1 => format!(" from {first} on"),
        Some(msgs) => format!(" ({msgs})"),
        None => String::new(),
    }
}

/// `msg=a-12, a-13`；都没有编号的没有。
fn msgs(of: &[&Item]) -> Option<String> {
    let msgs = of.iter().map(|item| plain(&item.msg));
    let msgs: Vec<String> = msgs.filter(|msg| !msg.is_empty()).collect();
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
