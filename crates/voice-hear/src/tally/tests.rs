use super::quietest;

#[test]
fn the_cut_moves_to_the_quietest_spot_within_reach() {
    // 0～1 秒有声，0.7～0.75 秒有一个短停顿。从 0.9 秒找，前后 0.4 秒以内：挪到停顿里。
    let mut audio = vec![0.5_f32; 16_000];
    for sample in &mut audio[11_200..12_000] {
        *sample = 0.0;
    }
    let at = quietest(&audio, 0, 14_400, 6_400, (0, 16_000), 160);
    assert!((11_200..12_000).contains(&at), "moved to {at}");
    // 停顿在找的范围以外：不挪过去，一样响的地方取离估计最近的那一格。
    let at = quietest(&audio, 0, 4_000, 3_200, (0, 16_000), 160);
    assert!(at.abs_diff(4_000) <= 80, "moved to {at}");
    // 不出给定的范围。
    let at = quietest(&audio, 0, 11_000, 6_400, (10_000, 11_500), 160);
    assert!((10_000..=11_500).contains(&at), "moved to {at}");
}
