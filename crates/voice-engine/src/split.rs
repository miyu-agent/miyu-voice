//! 把头脑一边出的字切成句子。规则和语音助手的 `reply.rs` 相同（那一份只参考、不依赖）：句末是「。！？…」和换行；半角的
//! `.!?` 后面跟着空白才算；围栏代码块（`CommonMark` 的围栏）没合上时不切；以 `|` 开头的表格行不切。一轮结束时把剩下的半句
//! 交出去。
//!
//! 和 `reply.rs` 不同的两处，都是为了「一个字一个字来的，和整段一次来的，切出来的句子相同」：
//!
//! 1. 连着的几个句末标点和跟在后面的收尾引号、括号（「？！」「。」」）算一处，切在这一串的后面。
//! 2. 一串句末标点要等到后面又来了字才切：最后一个字是「。」的时候还不知道后面会不会再来一个「」」。一轮结束时不用等。
//!
//! 攒着的字有上限（[`crate::SPLIT_MAX`]）：到了还切不出一句（例如没合上的代码块），整段按这个长度一截截交出去。

use crate::SPLIT_MAX;

/// 切句的。
#[derive(Debug, Clone, Default)]
pub struct Splitter {
    /// 还没交出去的字。
    pending: String,
    /// `pending` 的字数。
    chars: usize,
    /// `pending` 是从一行的中间开始的（上一次切在了行中间）：这一行不当成表格行、围栏。
    mid_line: bool,
    /// `pending` 开头时开着的围栏（只有按上限整段交出去时才会有）。
    carry: Option<(char, usize)>,
}

impl Splitter {
    /// 接上一段字，交回凑够了的整句（照先后，可能没有）。
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.pending.push_str(text);
        self.chars += text.chars().count();
        let (cuts, _) = self.scan(false);
        let mut out = self.take(&cuts);
        if self.chars > SPLIT_MAX {
            let (_, fence) = self.scan(false);
            let all = self.pending.len();
            out.extend(self.take(&[all]));
            self.carry = fence;
        }
        out
    }

    /// 一轮结束了（或者开始用工具）：剩下的全交出去，从头开始。
    pub fn finish(&mut self) -> Vec<String> {
        let (mut cuts, _) = self.scan(true);
        cuts.push(self.pending.len());
        let out = self.take(&cuts);
        *self = Splitter::default();
        out
    }

    /// 攒着多少个字。
    #[must_use]
    pub fn held(&self) -> usize {
        self.chars
    }

    /// 按 `cuts`（升序的字节位置）切出句子，去掉两头的空白，空的不要；切掉的从 `pending` 里拿走。
    fn take(&mut self, cuts: &[usize]) -> Vec<String> {
        let Some(&last) = cuts.last() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut from = 0;
        for &cut in cuts {
            if cut > from {
                let sentence = self.pending[from..cut].trim();
                out.extend(chunks(sentence));
                from = cut;
            }
        }
        let taken: String = self.pending.drain(..last).collect();
        self.chars -= taken.chars().count();
        if !taken.is_empty() {
            self.mid_line = !taken.ends_with('\n');
        }
        self.carry = None;
        out
    }

    /// 找能切的地方（字节位置，升序），并交回扫到最后时开着的围栏。`at_end`：后面不会再来字了，最后一串句末标点也能切。
    fn scan(&self, at_end: bool) -> (Vec<usize>, Option<(char, usize)>) {
        let text = self.pending.as_str();
        let mut fence = self.carry;
        let mut cuts = Vec::new();
        let mut start = 0;
        for (index, line) in text.split_inclusive('\n').enumerate() {
            let at = start;
            start += line.len();
            // 上一次切在行中间时，头一行是半行：不当成表格行、围栏。
            let whole = index > 0 || !self.mid_line;
            if whole {
                match (fence, fence_marker(line)) {
                    (None, Some((mark, count, info))) => {
                        // 反引号的围栏，后面的说明里不能再有反引号（那是行内代码）。
                        if mark != '`' || !info.contains('`') {
                            fence = Some((mark, count));
                        }
                        continue;
                    }
                    (Some((open, opened)), Some((mark, count, info)))
                        if mark == open && count >= opened && info.trim().is_empty() =>
                    {
                        fence = None;
                    }
                    _ => {}
                }
            }
            if fence.is_some() || (whole && line.trim_start().starts_with('|')) {
                continue;
            }
            line_cuts(text, at, line, at_end, &mut cuts);
        }
        (cuts, fence)
    }
}

/// 一行里能切的地方：一串句末标点（加上跟在后面的收尾引号、括号）的后面，并且后面已经来了字（或者 `at_end`）。
fn line_cuts(text: &str, at: usize, line: &str, at_end: bool, cuts: &mut Vec<usize>) {
    let after = |offset: usize, c: char| text[at + offset + c.len_utf8()..].chars().next();
    let mut chars = line.char_indices().peekable();
    while let Some((offset, c)) = chars.next() {
        if !ends(c, after(offset, c)) {
            continue;
        }
        let mut end = at + offset + c.len_utf8();
        // 后面那个半角的 `.!?` 是最后一个字时，还不知道它算不算这一串：等下一个字来了再说。
        let mut undecided = false;
        while let Some(&(next_offset, next)) = chars.peek() {
            let following = after(next_offset, next);
            if !(ends(next, following) || closes(next)) {
                undecided = following.is_none() && !at_end && matches!(next, '.' | '!' | '?');
                break;
            }
            end = at + next_offset + next.len_utf8();
            chars.next();
        }
        if !undecided && (end < text.len() || at_end) {
            cuts.push(end);
        }
    }
}

/// `c` 是不是句末：「。！？…」和换行；半角的 `.!?` 后面跟着空白才算（`next` 是后面那个字，还没来的是 `None`）。
fn ends(c: char, next: Option<char>) -> bool {
    match c {
        '。' | '！' | '？' | '…' | '\n' => true,
        '.' | '!' | '?' => next.is_some_and(char::is_whitespace),
        _ => false,
    }
}

/// 收尾的引号、括号：跟在句末标点后面的算进这一句。
fn closes(c: char) -> bool {
    matches!(
        c,
        '”' | '’' | '」' | '』' | '）' | '】' | '》' | ')' | ']' | '"' | '\''
    )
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

/// 一句太长的按 [`SPLIT_MAX`] 个字一截截交；空的不要。
fn chunks(sentence: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut piece = String::new();
    let mut count = 0;
    for c in sentence.chars() {
        piece.push(c);
        count += 1;
        if count == SPLIT_MAX {
            out.push(std::mem::take(&mut piece));
            count = 0;
        }
    }
    let piece = piece.trim();
    if !piece.is_empty() {
        out.push(piece.to_string());
    }
    out.retain(|s| !s.trim().is_empty());
    out
}

#[cfg(test)]
mod tests;
