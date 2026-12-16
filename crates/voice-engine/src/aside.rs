//! 括号里的旁白不念（施工 LV-21）：模型有时把「不想说话」写成一句括号里的旁白（「（不插话。）」「（笑）」），这些字不合成、
//! 不上字幕。
//!
//! 规则：全角 `（…）` 和半角 `(…)` 都算，同一种的一对才算一对（`（…)` 不算）；不嵌套：一个开括号往后找同一种的收括号，
//! 中间先碰到同一种的开括号就不算一对，这个开括号原样留着；没有配上对的括号原样留着。按字符处理。

/// 两种括号：开、收。
const PAIRS: [(char, char); 2] = [('（', '）'), ('(', ')')];

/// 去掉一句里成对括号括起来的部分（连同括号）。一对都没有时交回 `None`（这一句原样用）；去掉了的交回剩下的字，
/// 去掉两头的空白，括号两边都是空白的只留一个。
pub(crate) fn strip(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().collect();
    let ends = pair_ends(&chars);
    if ends.iter().all(Option::is_none) {
        return None;
    }
    let mut out = String::new();
    let mut index = 0;
    while let Some(&c) = chars.get(index) {
        if let Some(Some(end)) = ends.get(index) {
            index = end + 1;
            // 括号两边都是空白：跳过后面那一个，不留两个空白。
            let before = out.chars().next_back().is_some_and(char::is_whitespace);
            if before && chars.get(index).copied().is_some_and(char::is_whitespace) {
                index += 1;
            }
            continue;
        }
        out.push(c);
        index += 1;
    }
    Some(out.trim().to_string())
}

/// 还有没有要念的字：字母、数字、汉字、假名等（Unicode 的字母和数字）；标点、空白、表情符号不算。
pub(crate) fn has_words(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// 每个位置上的开括号配上的收括号在哪里（不是开括号、配不上的是 `None`）。从后往前扫一遍，记着每一种括号后面最近的
/// 开、收各在哪里。
fn pair_ends(chars: &[char]) -> Vec<Option<usize>> {
    let mut ends = vec![None; chars.len()];
    // 每一种：后面最近的开括号、收括号的位置。
    let mut next: [(Option<usize>, Option<usize>); 2] = [(None, None); 2];
    for (index, &c) in chars.iter().enumerate().rev() {
        for (kind, (open, close)) in PAIRS.iter().enumerate() {
            let Some((next_open, next_close)) = next.get_mut(kind) else {
                continue;
            };
            if c == *open {
                if let Some(end) = *next_close
                    && next_open.is_none_or(|other| end < other)
                    && let Some(slot) = ends.get_mut(index)
                {
                    *slot = Some(end);
                }
                *next_open = Some(index);
            } else if c == *close {
                *next_close = Some(index);
            }
        }
    }
    ends
}

#[cfg(test)]
mod tests;
