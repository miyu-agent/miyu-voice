//! 念之前的禁词（施工 LV-14）：一句话里带了词表里的词，这一句不念、不上字幕。比的办法和直播仓库筛子（`live-sieve` 的
//! `text.rs` 里的 `Words`）一样：词去掉两头的空白、转小写，去完是空的丢掉（不然什么都命中）；文字只转小写；包含就算。
//! 不做全角半角、重复字、谐音这些归一。

/// 最多收多少个词（总线约定的上限，宿主先查过；这里再截一次）。
pub const BANNED_MAX: usize = 2000;

/// 一份词表。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Banned(Vec<String>);

impl Banned {
    /// 照筛子的规则整理：去两头空白、转小写，空的丢掉；最多 [`BANNED_MAX`] 个。
    #[must_use]
    pub fn new(words: &[String]) -> Banned {
        Banned(
            words
                .iter()
                .map(|word| word.trim().to_lowercase())
                .filter(|word| !word.is_empty())
                .take(BANNED_MAX)
                .collect(),
        )
    }

    /// 有几个词。
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// 一个词都没有。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `text` 带了哪个词：交回它在整理过的词表里是第几个（从 0 数），没带交回 `None`。
    #[must_use]
    pub fn hit(&self, text: &str) -> Option<usize> {
        if self.0.is_empty() {
            return None;
        }
        let lowered = text.to_lowercase();
        self.0
            .iter()
            .position(|word| lowered.contains(word.as_str()))
    }
}

#[cfg(test)]
mod tests;
