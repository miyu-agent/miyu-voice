//! 逐窗认人以后的两件事：小片由盖住它的窗投票；切点挪到附近能量最低的地方。

use crate::roster::Roster;

/// 一个算过声纹的窗：起止的采样位置和声纹（算不出来的是 `None`，不参加投票）。
#[derive(Debug, Clone)]
pub(crate) struct Window {
    pub start: u64,
    pub end: u64,
    pub voice: Option<Vec<f32>>,
}

/// 小片的说话人：花名册里的下标；`None` 是「不认得」（和谁都不到「可能」的相似度）。
pub(crate) type Label = Option<usize>;

/// 一个窗投给谁、相似度多少。花名册是空的时候投「不认得」，相似度记 0。
fn label(roster: &Roster, voice: &[f32], maybe: f32) -> (Label, f32) {
    match roster.rank(voice) {
        Some(ranking) if ranking.score >= maybe => (Some(ranking.best), ranking.score),
        Some(ranking) => (None, ranking.score),
        None => (None, 0.0),
    }
}

/// `[start, end)` 这个小片由完整盖住它的窗投票：票多的赢，票数一样时相似度加起来高的赢，再一样时先出现的赢。没有窗
/// 盖住它（或者盖住它的窗都没算出声纹）交回 `None`。
///
/// 每次投票都拿现在的花名册重新比：区间中间新开了一个人，之前算过的窗也能投给他，不会因为花名册变了在同一个人中间切一刀。
pub(crate) fn vote<'a>(
    windows: impl IntoIterator<Item = &'a Window>,
    start: u64,
    end: u64,
    roster: &Roster,
    maybe: f32,
) -> Option<Label> {
    let mut tally: Vec<(Label, usize, f32)> = Vec::new();
    for window in windows {
        let Some(voice) = &window.voice else {
            continue;
        };
        if window.start > start || window.end < end {
            continue;
        }
        let (who, score) = label(roster, voice, maybe);
        if let Some(entry) = tally.iter_mut().find(|entry| entry.0 == who) {
            entry.1 += 1;
            entry.2 += score;
        } else {
            tally.push((who, 1, score));
        }
    }
    tally
        .into_iter()
        .fold(None, |top: Option<(Label, usize, f32)>, entry| match top {
            Some(high) if (entry.1, entry.2) <= (high.1, high.2) => Some(high),
            _ => Some(entry),
        })
        .map(|(who, _, _)| who)
}

/// 在 `around` 前后 `search` 个采样里找能量最低的地方，交回它的采样位置；不出 `[low, high]`。`audio` 的第一个采样在
/// `audio_start`。按 `frame` 个采样一格算能量（平方和），取最低的那一格的中点；一样低的取离 `around` 最近的。一格都放不下时
/// 交回 `around`（夹在 `[low, high]` 里）。
pub(crate) fn quietest(
    audio: &[f32],
    audio_start: u64,
    around: u64,
    search: u64,
    (low, high): (u64, u64),
    frame: u64,
) -> u64 {
    let audio_end = audio_start + as_u64(audio.len());
    let from = around.saturating_sub(search).max(low).max(audio_start);
    let to = (around + search).min(high).min(audio_end);
    let frame = frame.max(1);
    let mut best: Option<(f32, u64, u64)> = None;
    let mut at = from;
    while at + frame <= to {
        let samples = &audio[index(at - audio_start)..index(at + frame - audio_start)];
        let loudness = samples.iter().map(|s| s * s).sum::<f32>();
        let middle = at + frame / 2;
        let distance = middle.abs_diff(around);
        let better = match best {
            None => true,
            Some((quiet, near, _)) => loudness < quiet || (loudness <= quiet && distance < near),
        };
        if better {
            best = Some((loudness, distance, middle));
        }
        at += frame;
    }
    best.map_or(around.clamp(low, high.max(low)), |(_, _, middle)| middle)
}

/// 采样数转成位置。
pub(crate) fn as_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}

/// 位置差转成下标。
pub(crate) fn index(n: u64) -> usize {
    usize::try_from(n).unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests;
