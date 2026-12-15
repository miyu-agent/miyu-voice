//! 施工单 LV-2 第四节第 2 条「短插话」：假的人声检测静 0.6 秒才算说完（像 Silero），0.15 秒的停顿留在同一个区间里，
//! 窗投票切不开，只能靠看尾巴补切。

use super::gap;
use crate::fake::{
    BING, FakeEmbedder, FakeVad, JIA, YI, axis, hear, join, names, pieces, samples, voice,
};
use crate::tally::as_u64;
use crate::{Config, Hearer, Roster};

/// 登记了甲、乙，人声检测静 0.6 秒才算说完的一套。
fn patient() -> Hearer<FakeVad, FakeEmbedder> {
    let mut roster = Roster::new();
    assert!(roster.enroll("甲", &axis(JIA)));
    assert!(roster.enroll("乙", &axis(YI)));
    Hearer::new(
        FakeVad::with_hangover(0.6),
        FakeEmbedder,
        Config::default(),
        roster,
    )
}

#[test]
fn a_short_reply_after_a_gap_is_cut_off_when_the_voice_changes() {
    // 甲说 3 秒、停 0.15 秒、乙说 0.6 秒：切成两个片段，后一个是补切的。
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 3.0),
        voice(0.0, 0.15),
        voice(YI, 0.6),
        voice(0.0, 1.0),
    ]);
    let mut hearer = patient();
    let heard = pieces(&hear(&mut hearer, &audio, 320));
    assert_eq!(names(&heard), ["甲", "乙"], "{heard:?}");
    assert!(!heard[0].tail && heard[1].tail, "{heard:?}");
    // 切在空隙里（3.5～3.65 秒），两段接得上。
    let cut = heard[0].end;
    assert!(
        (as_u64(samples(3.5))..=as_u64(samples(3.65))).contains(&cut),
        "cut at {cut}"
    );
    assert_eq!(heard[0].end, heard[1].start);
}

#[test]
fn the_same_voice_after_a_gap_is_not_cut() {
    // 甲说 3 秒、停 0.15 秒、甲再说 0.6 秒：不切。
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 3.0),
        voice(0.0, 0.15),
        voice(JIA, 0.6),
        voice(0.0, 1.0),
    ]);
    let mut hearer = patient();
    let heard = pieces(&hear(&mut hearer, &audio, 320));
    assert_eq!(names(&heard), ["甲"], "{heard:?}");
    assert!(!heard[0].tail);
}

#[test]
fn a_tail_that_sounds_like_nobody_is_not_cut() {
    // 施工 LV-3 第七节：甲说 3 秒、停 0.15 秒、丙（没登记，和甲、乙的相似度都是 0）说 0.6 秒。尾巴和谁都不像，没有别人
    // 出现的证据：不切，整段仍然是甲的。LV-2 的条件（和甲的相似度低于 0.40 就切）会在这里切出一截。
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 3.0),
        voice(0.0, 0.15),
        voice(BING, 0.6),
        voice(0.0, 1.0),
    ]);
    let mut hearer = patient();
    let heard = pieces(&hear(&mut hearer, &audio, 320));
    assert_eq!(names(&heard), ["甲"], "{heard:?}");
    assert!(!heard[0].tail, "{heard:?}");
    // 花名册里乙排在甲前面：尾巴和谁都是 0，「最像的」是乙、不是说话人，但相似度不够，仍然不切。
    let mut roster = Roster::new();
    assert!(roster.enroll("乙", &axis(YI)));
    assert!(roster.enroll("甲", &axis(JIA)));
    let mut hearer = Hearer::new(
        FakeVad::with_hangover(0.6),
        FakeEmbedder,
        Config::default(),
        roster,
    );
    let heard = pieces(&hear(&mut hearer, &audio, 320));
    assert_eq!(names(&heard), ["甲"], "{heard:?}");
}

#[test]
fn the_gap_and_the_tail_must_have_the_right_length() {
    let config = Config::default();
    let find = |parts: &[Vec<f32>]| gap(&join(parts), &config);
    // 0.15 秒的空隙、0.6 秒的尾巴：找得到，起止落在空隙上。
    let (from, to) = find(&[voice(JIA, 3.0), voice(0.0, 0.15), voice(YI, 0.6)]).expect("a gap");
    assert!(from >= samples(3.0) && to <= samples(3.15), "{from}..{to}");
    assert!(to - from >= config.tail_gap);
    // 空隙只有 0.1 秒：不算。
    assert_eq!(
        find(&[voice(JIA, 3.0), voice(0.0, 0.1), voice(YI, 0.6)]),
        None
    );
    // 尾巴只有 0.3 秒、或者有 2 秒：都不算。
    assert_eq!(
        find(&[voice(JIA, 3.0), voice(0.0, 0.15), voice(YI, 0.3)]),
        None
    );
    assert_eq!(
        find(&[voice(JIA, 3.0), voice(0.0, 0.15), voice(YI, 2.0)]),
        None
    );
    // 两个都合适时取空隙长的那个。
    let (from, _) = find(&[
        voice(JIA, 3.0),
        voice(0.0, 0.3),
        voice(YI, 0.3),
        voice(0.0, 0.15),
        voice(YI, 0.5),
    ])
    .expect("a gap");
    assert!(from >= samples(3.0) && from < samples(3.1), "picked {from}");
    // 空的、全是静音的片段不会崩。
    assert_eq!(find(&[]), None);
    assert_eq!(find(&[voice(0.0, 2.0)]), None);
}
