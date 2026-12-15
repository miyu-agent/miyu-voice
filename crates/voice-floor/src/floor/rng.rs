//! 一个小的随机数生成器（`SplitMix64`）：间隔在范围里随机取，同一个种子出同一串数。不加依赖。

use super::config::Span;

/// `SplitMix64`。状态只有一个 64 位的数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rng(u64);

impl Rng {
    /// 照种子建。
    pub(crate) fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    /// 下一个数。
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 在范围里取一个（两头都算）。范围反了的取最短。
    pub(crate) fn within(&mut self, span: Span) -> u64 {
        if span.max <= span.min {
            return span.min;
        }
        let width = span.max - span.min;
        match width.checked_add(1) {
            Some(count) => span.min + self.next() % count,
            None => span.min.wrapping_add(self.next()),
        }
    }
}

#[cfg(test)]
mod tests;
