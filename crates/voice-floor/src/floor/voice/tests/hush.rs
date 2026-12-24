//! 施工 LV-69：「让它停」以后的 30 秒里，不确定是对谁说的、安静了很久都不开轮；人对 AI 说话照样回（在 `voice/tests.rs`）。

use crate::floor::stage::{Stage, judged};
use crate::{Event, FloorConfig, Reason, To};

/// 安静 5 秒就开口的场控（默认 40 秒，比「让它停」以后的 30 秒长，看不出来）。
fn impatient() -> Stage {
    let config = FloorConfig {
        silence: 5_000,
        ..FloorConfig::default()
    };
    Stage::with(config, 5).player()
}

/// 一句不确定的话，说到 `end`。
fn unsure(stage: &mut Stage, line: &str, end: u64) {
    stage.at(end - 500, Event::Onset { at: end - 500 });
    stage.at(end, Event::Quiet { at: end });
    stage.at(end + 100, judged(line, To::Unsure, end));
}

fn starts(stage: &Stage) -> Vec<(u64, Reason)> {
    stage
        .starts()
        .into_iter()
        .map(|(at, start)| (at, start.reason))
        .collect()
}

#[test]
fn no_unsure_or_silence_round_starts_within_30_seconds_after_a_hush() {
    let mut stage = impatient();
    stage.at(1_000, Event::Hush);
    unsure(&mut stage, "l1", 4_000);
    stage.until(30_999);
    assert_eq!(starts(&stage), []);
    stage.until(31_000);
    assert_eq!(starts(&stage), [(31_000, Reason::Silence)]);

    let mut stage = impatient();
    stage.at(1_000, Event::Hush);
    unsure(&mut stage, "l1", 26_000);
    stage.until(30_999);
    assert_eq!(starts(&stage), []);
    stage.until(31_000);
    assert_eq!(starts(&stage), [(31_000, Reason::Unsure)]);
}

/// 对照：没有「让它停」的时候，同样的配置早就开了。
#[test]
fn the_same_floor_without_a_hush_starts_them() {
    let mut stage = impatient();
    stage.at(1_000, Event::Tick);
    stage.until(10_000);
    assert_eq!(starts(&stage), [(6_000, Reason::Silence)]);
    let mut stage = impatient();
    unsure(&mut stage, "l1", 4_000);
    stage.until(10_000);
    assert_eq!(starts(&stage), [(6_000, Reason::Unsure)]);
}
