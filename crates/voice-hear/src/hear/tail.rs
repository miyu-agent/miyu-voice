//! 片段交出去以前看它的尾巴（施工 LV-2）：换人后不到 1.5 秒的插话（「好的」「嗯」）落不满一个窗，投票切不开，会并进前
//! 一个人的片段。尾巴前面有一个够长的低能量空隙、尾巴本身长短合适时，单独给尾巴提取一次声纹，和这个片段的说话人比；
//! 不像就在空隙处切开。条件就是 [`Config`] 里 `tail_` 开头的那几个数。

use super::Hearer;
use super::cut::middle;
use crate::roster::cosine;
use crate::{Config, Embedder, Vad};

/// 看过尾巴以后怎么办。
pub(super) enum Tail {
    /// 没有够条件的尾巴（或者尾巴的声纹算不出来）：照常认人。
    None,
    /// 看过了，不切。带着整个片段的声纹（算不出来的是 `None`），认人时不再算一遍。
    Keep(Option<Vec<f32>>),
    /// 在这里切开：从片段开头数的采样数，在空隙的正中间。
    Cut(usize),
}

impl<V: Vad, E: Embedder> Hearer<V, E> {
    /// 看片段 `audio` 的尾巴。「这个片段的说话人」是整个片段的声纹在花名册里最像、并且相似度够「可能」的那个人，拿他在
    /// 花名册里的声纹和尾巴比；整个片段谁都不像（说话人还不知道）时不切。
    pub(super) fn tail(&mut self, audio: &[f32]) -> Tail {
        let Some((gap_start, gap_end)) = gap(audio, &self.config) else {
            return Tail::None;
        };
        let Some(tail) = self.embedder.embed(&audio[gap_end..]) else {
            return Tail::None;
        };
        let whole = self.embedder.embed(middle(audio, self.config.embed_max));
        let Some(voice) = &whole else {
            return Tail::Keep(None);
        };
        let speaker = match self.roster.rank(voice) {
            Some(ranking) if ranking.score >= self.config.maybe => ranking.best,
            _ => return Tail::Keep(whole),
        };
        let reference = &self.roster.people()[speaker].voice;
        if cosine(&tail, reference) < self.config.tail_differ {
            Tail::Cut(gap_start + (gap_end - gap_start) / 2)
        } else {
            Tail::Keep(whole)
        }
    }
}

/// 找尾巴前面的空隙：按 [`Config::energy_frame`] 一格算能量（平方和），不高于各格中位数乘以 [`Config::gap_level`] 的
/// 算低能量；连着的低能量格不短于 [`Config::tail_gap`]，并且空隙以后到结尾在 [`Config::tail_min`] 和
/// [`Config::tail_max`] 之间的，是一个候选。有几个候选时取空隙最长的，一样长取靠后的。交回空隙的起止（从片段开头数的
/// 采样数）。
pub(super) fn gap(audio: &[f32], config: &Config) -> Option<(usize, usize)> {
    let frame = config.energy_frame.max(1);
    let energy: Vec<f32> = audio
        .chunks_exact(frame)
        .map(|chunk| chunk.iter().map(|sample| sample * sample).sum())
        .collect();
    let mut sorted = energy.clone();
    sorted.sort_by(f32::total_cmp);
    let median = *sorted.get(sorted.len() / 2)?;
    let low = median * config.gap_level;
    let mut best: Option<(usize, usize)> = None;
    let mut run_start: Option<usize> = None;
    for index in 0..=energy.len() {
        let quiet = energy.get(index).is_some_and(|value| *value <= low);
        match (quiet, run_start) {
            (true, None) => run_start = Some(index),
            (false, Some(first)) => {
                run_start = None;
                let (from, to) = (first * frame, index * frame);
                let tail = audio.len() - to;
                let long_enough = to - from >= config.tail_gap;
                let fits = (config.tail_min..=config.tail_max).contains(&tail);
                if long_enough && fits && best.is_none_or(|(start, end)| to - from >= end - start) {
                    best = Some((from, to));
                }
            }
            _ => {}
        }
    }
    best
}

#[cfg(test)]
mod tests;
