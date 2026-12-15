//! 小的随机数生成器：同一个种子出同一串数，范围两头都取得到，不出界。

use super::Rng;
use crate::Span;

#[test]
fn the_same_seed_gives_the_same_numbers_and_another_seed_others() {
    let take = |seed| {
        let mut rng = Rng::new(seed);
        (0..8).map(|_| rng.next()).collect::<Vec<u64>>()
    };
    assert_eq!(take(42), take(42));
    assert_ne!(take(42), take(43));
}

#[test]
fn within_stays_inside_the_span_and_reaches_both_ends() {
    let mut rng = Rng::new(1);
    let span = Span { min: 200, max: 205 };
    let values: Vec<u64> = (0..1_000).map(|_| rng.within(span)).collect();
    assert!(values.iter().all(|value| (200..=205).contains(value)));
    assert!(values.contains(&200) && values.contains(&205));
    assert_eq!(rng.within(Span { min: 9, max: 3 }), 9, "反了的范围取最短");
    assert_eq!(rng.within(Span { min: 7, max: 7 }), 7);
    // 整个 u64 的范围：宽度加一会溢出，不能崩。
    let _ = rng.within(Span {
        min: 0,
        max: u64::MAX,
    });
}
