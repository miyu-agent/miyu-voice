//! 把头脑一边出的字切成句子。规则和语音助手的 `reply.rs` 相同（那一份只参考、不依赖）：句末是「。！？…」和换行；半角的
//! `.!?` 后面跟着空白才算；以 `|` 开头的表格行不切。一轮结束时把剩下的半句交出去。
//!
//! 和 `reply.rs` 不同的两处，都是为了「一个字一个字来的，和整段一次来的，切出来的句子相同」：
//!
//! 1. 连着的几个句末标点和跟在后面的收尾引号、括号（「？！」「。」」）算一处，切在这一串的后面。
//! 2. 一串句末标点要等到后面又来了字才切：最后一个字是「。」的时候还不知道后面会不会再来一个「」」。一轮结束时不用等。
//!
//! 来源行不交出去（施工 LV-72）：只有链接的一行、「标题 ( 网址 )」的一行（[`voice_common::speakable::only_links`]），连同紧挨着
//! 的上面那一行小标题（「来源：」）。要整行来了才认得，所以：
//!
//! - 头一个有话要念的行（前面的空行、来源行不算）照旧边来边切，开口不等；这一行里切出来的一截只有链接的不交出去。句末标点后
//!   面紧跟着括号的，看是不是括着网址再切（「标题? ( 网址 )」不切开），所以半角标点加空白的后面要多等一个字。
//! - 后面的每一行等整行来了（来了换行，或者一轮结束）再认、再切；小标题等到下一个不空的行也来全。
//!
//! 切句以前先过一层，不该念的不往下放（施工 LV-81，会话里的字不动）：
//!
//! - 场景里（[`Splitter::new`] 的 `brief`）一条回答只念头一段：头一个有话要念的段以后，空行一到，后面整段整段都不要；
//! - 围栏代码块（`CommonMark` 的围栏，没合上的到结束为止）；
//! - 整行是一对方括号、一对尖括号标记括着的（`[…]`、`<another-line>…</another-line>`），单独一个标记的行也算。行首带连字符
//!   的一对标记（程序自己的标记，照抄出来的）后面还有字的，去掉标记，字照念；
//! - 带 `</think>` 的一行：头一个有话要念的行去掉到它为止的（已经切出去的收不回来），后面的照念；别的行整行不要。`<think>`
//!   打头的一直不要到 `</think>`。
//!
//! 行首是 `[`、`<`、围栏记号的，看到分得清为止才放下去；别的字来一个放一个，所以平常的第一句不晚。
//!
//! 不交出去的有几个字经 [`Splitter::skipped`] 拿（记录用；空行以后的一段记一次）。
//!
//! 攒着的字有上限（[`crate::SPLIT_MAX`]）：到了还切不出一句，整段按这个长度一截截交出去。

mod cut;

use crate::SPLIT_MAX;
use cut::Cutter;

/// 内心话到这里为止。
const THINK_END: &str = "</think>";
/// 丢掉的一行里最多留着多少个字节看它是不是合上围栏。
const LINE_MAX: usize = 256;

/// 切句的。
#[derive(Debug, Clone, Default)]
pub struct Splitter {
    /// 一条回答只念头一段（场景里）。
    brief: bool,
    at: At,
    /// 还没分清要不要放下去的字；丢着的时候是眼下这一行（或者末尾几个字）。
    hold: String,
    /// 这一行前面有字丢掉了：剩下的是空的也不算空行。
    torn: bool,
    /// 正在丢的一段有几个字。
    lost: usize,
    skipped: Vec<usize>,
    cut: Cutter,
}

/// 眼下的字怎么对待。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum At {
    /// 在行首，还没分清。
    #[default]
    Start,
    /// 在一行里，照常放下去。
    Inside,
    /// 这一行剩下的不要。
    Rest,
    /// 围栏里：哪种字符、几个。
    Fence(char, usize),
    /// `<think>` 里。
    Think,
    /// 头一段说完了，后面的都不要。
    Over,
}

/// 行首的几个字看出来了什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    /// 还不清楚。
    Wait,
    /// 平常的字。
    Plain,
    /// 一对程序自己的标记，不要。
    Marker,
    /// `<think>` 打头。
    Think,
    /// `</think>`。
    ThinkEnd,
}

impl Splitter {
    /// `brief`：一条回答只念头一段。
    #[must_use]
    pub fn new(brief: bool) -> Splitter {
        Splitter {
            brief,
            ..Splitter::default()
        }
    }

    /// 是不是一条回答只念头一段。
    #[must_use]
    pub fn is_brief(&self) -> bool {
        self.brief
    }

    /// 接上一段字，交回凑够了的整句（照先后，可能没有）。
    pub fn push(&mut self, text: &str) -> Vec<String> {
        let mut out = Vec::new();
        // 攒一截平常的字再一起放下去。
        let mut down = String::new();
        for c in text.chars() {
            self.step(c, &mut down, &mut out);
        }
        self.down(&mut down, &mut out);
        out
    }

    /// 一条回答写完了（一轮结束、开始用工具）：剩下的全交出去，从头开始。
    pub fn finish(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        let mut down = String::new();
        if matches!(self.at, At::Start) && !self.hold.trim().is_empty() {
            self.line(&mut down);
        }
        if self.at == At::Inside || self.at == At::Start {
            down.push_str(&self.hold);
        }
        self.down(&mut down, &mut out);
        out.extend(self.cut.finish());
        self.gone();
        *self = Splitter {
            brief: self.brief,
            skipped: self.skipped(),
            ..Splitter::default()
        };
        out
    }

    /// 上一次拿走以后，没交出去的各有几个字（来源行、内心话、标记、代码块；空行以后的一段一次）。
    pub fn skipped(&mut self) -> Vec<usize> {
        let mut skipped = std::mem::take(&mut self.skipped);
        skipped.extend(self.cut.skipped());
        skipped
    }

    /// 攒着多少个字。
    #[must_use]
    pub fn held(&self) -> usize {
        self.cut.held() + self.hold.chars().count()
    }

    /// 放下去切句。
    fn down(&mut self, down: &mut String, out: &mut Vec<String>) {
        if !down.is_empty() {
            out.extend(self.cut.push(down));
            // 上面丢掉的和下面丢掉的照先后记。
            self.skipped.extend(self.cut.skipped());
            down.clear();
        }
    }

    /// 正在丢的一段到头了，记一笔。
    fn gone(&mut self) {
        let lost = std::mem::take(&mut self.lost);
        if lost > 0 {
            self.skipped.push(lost);
        }
    }

    fn step(&mut self, c: char, down: &mut String, out: &mut Vec<String>) {
        match self.at {
            At::Start => {
                self.hold.push(c);
                if c == '\n' {
                    if self.hold.trim().is_empty() && !self.torn {
                        self.blank(down, out);
                    } else {
                        self.line(down);
                    }
                    // 一行放完就切：两层各自不要的，才照先后记。
                    self.down(down, out);
                    self.torn = false;
                    return;
                }
                if self.hold.trim_start().len() == c.len_utf8() && !c.is_whitespace() {
                    // 这一行不管要不要，上面一行已经说完了：第一句不等它。
                    out.extend(self.cut.next_line());
                    self.skipped.extend(self.cut.skipped());
                }
                match sign(&self.hold) {
                    Sign::Wait if self.hold.len() < SPLIT_MAX => {}
                    Sign::Wait | Sign::Plain => {
                        self.at = At::Inside;
                        // `<` 可能在这几个字的末尾，重新看一遍。
                        for c in std::mem::take(&mut self.hold).chars() {
                            self.inside(c, down, out);
                        }
                    }
                    Sign::Marker => {
                        self.lost += self.hold.trim().chars().count();
                        self.gone();
                        self.hold.clear();
                        self.torn = true;
                    }
                    Sign::Think => {
                        self.lost += self.hold.trim().chars().count();
                        self.hold.clear();
                        self.at = At::Think;
                    }
                    Sign::ThinkEnd => self.think_end(down, out),
                }
            }
            At::Inside => self.inside(c, down, out),
            At::Rest => {
                if c == '\n' {
                    self.gone();
                    self.at = At::Start;
                } else {
                    self.lost += 1;
                }
            }
            At::Think => {
                self.lost += 1;
                self.hold.push(c);
                if self.hold.ends_with(THINK_END) {
                    self.gone();
                    self.hold.clear();
                    (self.at, self.torn) = (At::Start, true);
                } else if self.hold.len() > LINE_MAX {
                    // 只要末尾几个字，看它合上没有。
                    let tail: String = self.hold.chars().rev().take(THINK_END.len()).collect();
                    self.hold = tail.chars().rev().collect();
                }
            }
            At::Fence(mark, count) => {
                self.keep(c);
                if c == '\n' {
                    let line = std::mem::take(&mut self.hold);
                    let closed = fence_marker(&line).is_some_and(|(of, n, rest)| {
                        of == mark && n >= count && rest.trim().is_empty()
                    });
                    if closed {
                        self.gone();
                        self.at = At::Start;
                    }
                }
            }
            At::Over => {
                self.keep(c);
                if c == '\n' && std::mem::take(&mut self.hold).trim().is_empty() {
                    self.gone();
                }
            }
        }
    }

    /// 丢着的一行里的一个字：数上，留着看这一行是什么。
    fn keep(&mut self, c: char) {
        if !c.is_whitespace() {
            self.lost += 1;
        }
        if self.hold.len() < LINE_MAX || (c == '\n' && !self.hold.trim().is_empty()) {
            self.hold.push(c);
        }
    }

    /// 平常的一行里的一个字：可能是 `</think>` 的先攒着，别的放下去。
    fn inside(&mut self, c: char, down: &mut String, out: &mut Vec<String>) {
        self.hold.push(c);
        if self.hold == THINK_END {
            self.think_end(down, out);
            return;
        }
        while !THINK_END.starts_with(self.hold.as_str()) {
            down.push(self.hold.remove(0));
        }
        if c == '\n' {
            // 换行不会在 `</think>` 里，上面已经全放下去了。
            self.down(down, out);
            self.at = At::Start;
        }
    }

    /// 到了 `</think>`：头一个有话要念的行去掉到这里为止的，后面的接着看；别的行整行不要。
    fn think_end(&mut self, down: &mut String, out: &mut Vec<String>) {
        self.down(down, out);
        self.hold.clear();
        let streaming = self.cut.streaming();
        self.lost += self.cut.drop_line() + THINK_END.len();
        if streaming {
            self.gone();
            (self.at, self.torn) = (At::Start, true);
        } else {
            self.at = At::Rest;
        }
    }

    /// 行首攒着的是整整一行（一条回答的最后一行可以没有换行）：不念的丢掉，别的放下去。
    fn line(&mut self, down: &mut String) {
        let line = std::mem::take(&mut self.hold);
        let chars = line.trim().chars().count();
        if let Some((mark, count, info)) = fence_marker(&line).filter(|_| !self.torn)
            // 反引号的围栏，后面的说明里不能再有反引号（那是行内代码）。
            && (mark != '`' || !info.contains('`'))
        {
            self.lost += chars;
            self.at = At::Fence(mark, count);
        } else if enclosed(line.trim()) {
            self.skipped.push(chars);
        } else {
            down.push_str(&line);
        }
    }

    /// 空行：场景里头一段说完了，后面的都不要。
    fn blank(&mut self, down: &mut String, out: &mut Vec<String>) {
        self.down(down, out);
        if self.brief && self.cut.begun() {
            out.extend(self.cut.close());
            self.skipped.extend(self.cut.skipped());
            self.hold.clear();
            self.at = At::Over;
        } else {
            down.push_str(&std::mem::take(&mut self.hold));
        }
    }
}

/// 行首的几个字（还没有换行）是什么。
fn sign(hold: &str) -> Sign {
    let text = hold.trim_start();
    let Some(head) = text.chars().next() else {
        return Sign::Wait;
    };
    match head {
        '`' | '~' => {
            let marks = text.chars().take_while(|c| *c == head).count();
            if marks >= 3 || marks == text.chars().count() {
                Sign::Wait
            } else {
                Sign::Plain
            }
        }
        '[' => match squares(text) {
            Some(rest) if !rest.is_empty() => Sign::Plain,
            _ => Sign::Wait,
        },
        '<' => angle(text),
        _ => Sign::Plain,
    }
}

/// `<` 打头的几个字。
fn angle(text: &str) -> Sign {
    if text == THINK_END {
        return Sign::ThinkEnd;
    }
    if THINK_END.starts_with(text) {
        return Sign::Wait;
    }
    if let Some(end) = text.strip_prefix("</") {
        // 单独一个收尾的标记。
        let after = end.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '-');
        let wait = after.is_empty() || after.starts_with('>') && after[1..].trim().is_empty();
        return if wait { Sign::Wait } else { Sign::Plain };
    }
    let Some((name, rest)) = opened(text) else {
        // `<`、`<nam`、`<name a="…"`：标记还没写完。
        let body = &text[1..];
        let name = body.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '-');
        let begins = body.is_empty() || body.starts_with(|c: char| c.is_ascii_alphabetic());
        let open = name.is_empty() || name.starts_with([' ', '/']) && !name.contains('>');
        return if begins && open {
            Sign::Wait
        } else {
            Sign::Plain
        };
    };
    if name == "think" {
        return Sign::Think;
    }
    match rest.split_once(&format!("</{name}>")) {
        // 带连字符的不是网页的标记：程序自己写给模型看的，照抄出来了。
        Some((_, "")) if name.contains('-') => Sign::Marker,
        Some((_, after)) if !after.trim().is_empty() => Sign::Plain,
        _ => Sign::Wait,
    }
}

/// `<名字 …>` 打头的：名字、它后面的。
fn opened(text: &str) -> Option<(&str, &str)> {
    let (tag, rest) = text.strip_prefix('<')?.split_once('>')?;
    let end = tag
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .unwrap_or(tag.len());
    let name = &tag[..end];
    let ok = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && (end == tag.len() || tag[end..].starts_with([' ', '/']));
    ok.then_some((name, rest))
}

/// `[` 打头的：连着的一对对方括号后面的；还没合上是 `None`。
fn squares(text: &str) -> Option<&str> {
    let mut depth = 0_usize;
    for (at, c) in text.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            let rest = text[at + c.len_utf8()..].trim_start();
            return if rest.starts_with('[') {
                squares(rest)
            } else {
                Some(rest)
            };
        }
    }
    None
}

/// 整行（去掉两头的空白）是一对方括号、一对尖括号标记括着的，或者只有一个标记。
fn enclosed(line: &str) -> bool {
    if line.starts_with('[') {
        return squares(line) == Some("");
    }
    if line.starts_with("</") {
        return line.ends_with('>')
            && opened(&line.replacen('/', "", 1)).is_some_and(|(_, rest)| rest.is_empty());
    }
    opened(line).is_some_and(|(name, rest)| {
        rest.is_empty()
            || rest
                .split_once(&format!("</{name}>"))
                .is_some_and(|(_, after)| after.is_empty())
    })
}

/// 一行是不是围栏（`CommonMark`）：前面最多 3 个空格，接着 3 个以上连着的反引号或 `~`。交回（哪种字符、几个、后面剩下的）。
fn fence_marker(line: &str) -> Option<(char, usize, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let mark = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let count = rest.len() - rest.trim_start_matches(mark).len();
    (count >= 3).then(|| (mark, count, &rest[count..]))
}

#[cfg(test)]
mod tests;
