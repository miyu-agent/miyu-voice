//! 切句（`split.rs` 说的规则）：上面那一层（`split.rs`）认过、放下来的字，按句末标点切；来源行整行认、不交出去。围栏、内心
//! 话、空行以后的都不会到这里。

use voice_common::speakable::{closes_with_url, is_source_label, only_links};

use crate::SPLIT_MAX;

/// 切句的。
#[derive(Debug, Clone, Default)]
pub(super) struct Cutter {
    /// 还没交出去的字。
    pending: String,
    /// `pending` 的字数。
    chars: usize,
    /// `pending` 是从一行的中间开始的（上一次切在了行中间）：这一行不当成表格行。
    mid_line: bool,
    /// 头一个有话要念的行到哪了（施工 LV-72）。
    first: First,
    /// 没交出去的来源行各有几个字，还没拿走的。
    skipped: Vec<usize>,
}

/// 头一个有话要念的行（`pending` 的开头在它的什么地方）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum First {
    /// 还没到。
    #[default]
    Before,
    /// 已经交出去过一截，还在这一行里。
    Inside,
    /// 过了。
    After,
}

/// 一处：在这里切，或者这一截不交出去。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mark {
    Cut(usize),
    Skip(usize, usize),
}

impl Cutter {
    /// 接上一段字，交回凑够了的整句（照先后，可能没有）。
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.pending.push_str(text);
        self.chars += text.chars().count();
        let marks = self.scan(false);
        let mut out = self.take(&marks);
        if self.chars > SPLIT_MAX {
            out.extend(self.take(&[Mark::Cut(self.pending.len())]));
        }
        out
    }

    /// 一轮结束了（或者开始用工具）：剩下的全交出去，从头开始。
    pub fn finish(&mut self) -> Vec<String> {
        let mut marks = self.scan(true);
        marks.push(Mark::Cut(self.pending.len()));
        let out = self.take(&marks);
        *self = Cutter {
            skipped: std::mem::take(&mut self.skipped),
            ..Cutter::default()
        };
        out
    }

    /// 上一次拿走以后，没交出去的来源行（只有链接的行、「标题 ( 网址 )」、它们的小标题）各有几个字（施工 LV-72）。
    pub fn skipped(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.skipped)
    }

    /// 攒着多少个字。
    #[must_use]
    pub fn held(&self) -> usize {
        self.chars
    }

    /// 有话要念了没有：交出去过，或者攒着的里有不是空行、小标题、来源行的。
    pub(super) fn begun(&self) -> bool {
        self.first != First::Before
            || self
                .pending
                .lines()
                .any(|line| !line.trim().is_empty() && !is_source_label(line) && !only_links(line))
    }

    /// 眼下这一行是不是边来边切的那一行（头一个有话要念的行）。
    pub(super) fn streaming(&self) -> bool {
        let line = self.pending.rfind('\n').map_or(0, |at| at + 1);
        self.first.after(&self.pending[..line]) != First::After
    }

    /// 眼下这一行还没交出去的不要了，交回几个字。
    pub(super) fn drop_line(&mut self) -> usize {
        let line = self.pending.rfind('\n').map_or(0, |at| at + 1);
        let gone = self.pending.split_off(line).chars().count();
        self.chars -= gone;
        gone
    }

    /// 下一行来了，还不知道要不要：来了字才能切的先切。
    pub(super) fn next_line(&mut self) -> Vec<String> {
        self.pending.push('字');
        let marks = self.scan(false);
        self.pending.pop();
        self.take(&marks)
    }

    /// 后面的不念了：攒着的交出来。末尾等着看下面是不是来源的小标题不要：下面的都不念了。
    pub(super) fn close(&mut self) -> Vec<String> {
        while let Some(line) = self.pending.lines().last() {
            let (empty, label) = (line.trim().is_empty(), is_source_label(line));
            if !empty && !label {
                break;
            }
            if label {
                self.skipped.push(line.trim().chars().count());
            }
            let rest = self.pending.trim_end_matches('\n').len();
            let at = self.pending[..rest].rfind('\n').map_or(0, |at| at + 1);
            self.pending.truncate(at);
        }
        self.finish()
    }

    /// 按 `marks`（升序）切出句子，去掉两头的空白，空的不要；不交出去的只记下几个字；切掉的从 `pending` 里拿走。
    fn take(&mut self, marks: &[Mark]) -> Vec<String> {
        let mut out = Vec::new();
        let mut from = 0;
        let mut first = self.first;
        for mark in marks {
            let (cut, to) = match *mark {
                Mark::Cut(at) => (at, at),
                Mark::Skip(start, end) => (start, end),
            };
            if cut > from {
                first = first.after(&self.pending[from..cut]);
                let sentence = self.pending[from..cut].trim();
                // 一行里切出来的一截只有链接的（「你看这个。标题? ( 网址 )」）同样不交出去。
                if only_links(sentence) {
                    self.skipped.push(sentence.chars().count());
                } else {
                    out.extend(chunks(sentence));
                }
            }
            if to > cut {
                let line = self.pending[cut..to].trim();
                self.skipped.push(line.chars().count());
            }
            from = from.max(to);
        }
        if from == 0 {
            return out;
        }
        let taken: String = self.pending.drain(..from).collect();
        self.chars -= taken.chars().count();
        self.mid_line = !taken.ends_with('\n');
        self.first = first;
        out
    }

    /// 找能切的地方和不交出去的行（升序）。`at_end`：后面不会再来字了，最后一串句末标点也能切。
    fn scan(&self, at_end: bool) -> Vec<Mark> {
        let text = self.pending.as_str();
        let mut marks = Vec::new();
        let mut start = 0;
        let mut first = self.first;
        // 上面是跟着来源行的小标题：下一个不空的行整行来全了、就是来源行（`sources_follow` 看过）。
        let mut labelled = false;
        for (index, line) in text.split_inclusive('\n').enumerate() {
            let at = start;
            start += line.len();
            // 上一次切在行中间时，头一行是半行：不当成表格行。
            let whole = index > 0 || !self.mid_line;
            let before = first;
            let streaming = before != First::After;
            first = before.after(line);
            if whole && line.trim_start().starts_with('|') {
                continue;
            }
            let complete = at_end || line.ends_with('\n');
            if !complete && !streaming {
                // 后面的行等整行来了再认（这已经是最后一行）。
                break;
            }
            if whole && complete {
                if is_source_label(line) {
                    match sources_follow(&text[start..], at_end) {
                        Some(true) => {
                            marks.push(Mark::Skip(at, start));
                            first = before;
                            labelled = true;
                            continue;
                        }
                        Some(false) => {}
                        // 下一行还没来全：小标题和它后面的都先等着。
                        None => break,
                    }
                } else if only_links(line) && (labelled || !streaming || !cut_inside(line)) {
                    marks.push(Mark::Skip(at, start));
                    labelled = false;
                    first = before;
                    continue;
                }
            }
            line_cuts(text, at, line, (at_end, complete), &mut marks);
        }
        marks
    }
}

impl First {
    /// 又过了 `text` 这么多字以后。
    fn after(self, text: &str) -> First {
        let mut state = self;
        for line in text.split_inclusive('\n') {
            if state == First::Before && line.trim().is_empty() {
                continue;
            }
            if state != First::After {
                state = if line.ends_with('\n') {
                    First::After
                } else {
                    First::Inside
                };
            }
        }
        state
    }
}

/// 头一行边来边切时，这一行有没有在中间切过（来源行的标题里不止一个「?」「!」）：切过的前半截已经交出去了，不能再说整行不交。
fn cut_inside(line: &str) -> bool {
    let mut marks = Vec::new();
    line_cuts(line, 0, line, (true, true), &mut marks);
    marks
        .iter()
        .any(|mark| matches!(mark, Mark::Cut(at) if !line[*at..].trim().is_empty()))
}

/// 小标题下面的 `text`：头一个不空的行是不是来源行。那一行还没来全、还没有的交回 `None`（一轮结束了就当没有）。
fn sources_follow(text: &str, at_end: bool) -> Option<bool> {
    let next = text
        .split_inclusive('\n')
        .find(|line| !line.trim().is_empty());
    match next {
        Some(line) if at_end || line.ends_with('\n') => Some(only_links(line)),
        None if at_end => Some(false),
        _ => None,
    }
}

/// 一行里能切的地方：一串句末标点（加上跟在后面的收尾引号、括号）的后面，并且后面已经来了字（或者 `at_end`）。后面到行尾只有
/// 括着的网址的（这一行还没 `complete` 时，到这里为止还像的）不切：那是来源行的标题（施工 LV-72）。
fn line_cuts(
    text: &str,
    at: usize,
    line: &str,
    (at_end, complete): (bool, bool),
    marks: &mut Vec<Mark>,
) {
    let line_end = at + line.len();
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
        let titled = end < line_end && closes_with_url(&text[end..line_end], complete);
        if !undecided && !titled && (end < text.len() || at_end) {
            marks.push(Mark::Cut(end));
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
