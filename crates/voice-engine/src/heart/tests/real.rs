//! 施工单 LV-6 第二节丙：心脏把人声真实的时刻交给场控；台本的行带上认人的把握程度。

use voice_hear::{Confidence, Who};

use voice_floor::What;

use super::stage::{Call, Stage, named_config};
use crate::{Entry, Msg, Thought};

/// 阿青叫了名字，开始一轮，两句各 2 秒合成好：交回舞台和第一句开播的时间。
fn speaking() -> (Stage, u64) {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    let text = "今天天气很好。我们去公园散步吧。".to_string();
    stage.think(1_200, Thought::Text { round, text });
    stage.think(1_250, Thought::Ended { round });
    stage.synth(1_300, Ok(2_000));
    stage.synth(1_300, Ok(2_000));
    stage.advance(1_700);
    let first = stage.plays()[0].0;
    (stage, first)
}

/// 场控留着这一轮（攒够了 `cut_after`）记了几笔（施工 LV-62 起嘴在开口时就停了，攒够的时刻从这里看）。
fn parked(stage: &Stage) -> usize {
    stage.logged(|entry| matches!(entry, Entry::Floor(note) if matches!(note.what, What::Park(_))))
}

fn stopped(stage: &Stage) -> Vec<u64> {
    stage
        .timed()
        .into_iter()
        .filter(|(_, call)| *call == Call::Stop)
        .map(|(at, _)| at)
        .collect()
}

#[test]
fn a_blip_whose_end_arrives_late_only_ducks() {
    // 400 毫秒的一声：开口的消息晚 300 毫秒到，停顿的消息在开口后 600 毫秒到，结束的消息在开口后 1100 毫秒才到。照消息到的
    // 时刻算，人声「持续」到了 800 毫秒会被打断；照真实的时刻算只有 400 毫秒。施工 LV-62：开口的消息到时这一句还剩 500 毫秒
    // 以上的开口就停；这里看的是照旧压低的那一种，所以开口从第一句播了 200 毫秒改到播了 1300 毫秒（消息到时剩 400 毫秒）。
    let (mut stage, first) = speaking();
    let onset = first + 1_300;
    stage.at(onset + 300, Msg::Onset { at: onset });
    stage.at(onset + 600, Msg::Pause { at: onset + 400 });
    stage.at(onset + 1_100, Msg::Quiet { at: onset + 400 });
    stage.advance(first + 6_000);
    assert!(stopped(&stage).is_empty(), "{:?}", stage.calls());
    assert!(
        !stage
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Interrupt { .. }))
    );
    assert_eq!(stage.plays().len(), 2);
}

#[test]
fn the_first_reply_counts_from_the_real_end_of_the_voice() {
    // 人声 0～1000，结束的消息 1600 才到；认完、开始一轮、合成好在 1750：真实的结束以后已经过了 600 毫秒，一到就播。
    let mut stage = Stage::new(named_config());
    stage.at(300, Msg::Onset { at: 0 });
    stage.at(1_600, Msg::Quiet { at: 1_000 });
    let piece = stage.piece(
        1_600,
        (0, 1_000),
        Some(Who::Named("阿青".to_string())),
        Confidence::Sure,
    );
    stage.heard(1_700, piece, "小满，说点什么", true);
    let round = stage.round();
    let text = "好的。".to_string();
    stage.think(1_710, Thought::Text { round, text });
    stage.think(1_720, Thought::Ended { round });
    stage.synth(1_750, Ok(1_000));
    stage.advance(3_000);
    assert_eq!(stage.plays()[0].0, 1_750);
}

#[test]
fn a_time_later_than_now_counts_as_now() {
    // 第二句（first + 2000 起）播着时开口，带的时刻比现在晚 100 毫秒：当成现在，800 毫秒（默认的 cut_after）以后留着这一轮。
    // 施工 LV-62：嘴在开口时就停（原来是 800 毫秒以后停），攒够的时刻改看场控记的「留着」。
    let (mut stage, first) = speaking();
    let onset = first + 2_200;
    stage.at(onset, Msg::Onset { at: onset + 100 });
    assert_eq!(stopped(&stage), [onset]);
    stage.advance(onset + 799);
    assert_eq!(parked(&stage), 0);
    stage.advance(onset + 800);
    assert_eq!(parked(&stage), 1);
    stage.advance(onset + 1_000);
    assert_eq!(stopped(&stage), [onset]);
}

#[test]
fn a_line_carries_how_sure_the_speaker_is() {
    let mut stage = Stage::new(named_config());
    stage.at(0, Msg::Onset { at: 0 });
    stage.at(1_000, Msg::Quiet { at: 1_000 });
    let piece = stage.piece(
        1_000,
        (0, 1_000),
        Some(Who::Named("阿青".to_string())),
        Confidence::Likely,
    );
    stage.heard(1_100, piece, "我们走吧", true);
    let lines: Vec<Confidence> = stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Record(line) => Some(line.confidence),
            _ => None,
        })
        .collect();
    assert_eq!(lines, [Confidence::Likely]);
}

#[test]
fn the_cut_counts_from_the_real_onset() {
    // 开口的消息晚 300 毫秒到：攒够 800 毫秒人声是从真实的开口算，开口的消息到了以后 500 毫秒就留着这一轮。施工 LV-62：嘴在
    // 开口的消息到时就停（原来是攒够时停），攒够的时刻改看场控记的「留着」。
    let (mut stage, first) = speaking();
    let onset = first + 2_200;
    stage.at(onset + 300, Msg::Onset { at: onset });
    assert_eq!(stopped(&stage), [onset + 300]);
    stage.advance(onset + 799);
    assert_eq!(parked(&stage), 0);
    stage.advance(onset + 800);
    assert_eq!(parked(&stage), 1);
    stage.advance(onset + 1_200);
    assert_eq!(stopped(&stage), [onset + 300]);
}
