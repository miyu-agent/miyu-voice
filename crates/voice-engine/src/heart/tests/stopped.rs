//! 施工 LV-51：头脑叫停一轮（`Thought::Stopped`，人从外面打断了核心那一轮）：正在播的停下、排着的丢掉、留着的（被人声打断
//! 留着的）作废；告诉头脑的是「收住」（`cancel`），不是「打断」，不报听到了哪里；字幕记这一轮被打断。

use super::stage::{Call, Stage, named_config};
use crate::{Entry, Msg, RoundState, Thought};

/// 阿青叫了小满，小满回三句（各 3 秒），第一句开播。
fn speaking() -> (Stage, u64) {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.think(1_200, Thought::Started { round });
    stage.think(
        1_200,
        Thought::Text {
            round,
            text: "第一句说完了。第二句也说完了。第三句。".to_string(),
        },
    );
    stage.think(1_250, Thought::Ended { round });
    stage.synth_all(1_300, 3_000);
    stage.advance(2_000);
    assert_eq!(stage.plays().len(), 1);
    (stage, round)
}

fn told(stage: &Stage) -> (usize, usize) {
    let calls = stage.calls();
    (
        calls
            .iter()
            .filter(|call| matches!(call, Call::Cancel(_)))
            .count(),
        calls
            .iter()
            .filter(|call| matches!(call, Call::Interrupt { .. }))
            .count(),
    )
}

#[test]
fn stopping_a_playing_round_stops_it_and_tells_the_brain_it_was_cancelled() {
    let (mut stage, round) = speaking();
    stage.think(2_500, Thought::Stopped { round });
    assert!(stage.calls().contains(&Call::Stop));
    assert_eq!(told(&stage), (1, 0), "收住，不是打断");
    stage.advance(30_000);
    assert_eq!(stage.plays().len(), 1, "后面两句不念");
    assert_eq!(
        stage.logged(|e| *e
            == Entry::Round {
                round,
                state: RoundState::Interrupted
            }),
        1
    );
}

#[test]
fn stopping_a_parked_round_drops_it() {
    let (mut stage, round) = speaking();
    // 人声打断：留着（施工 LV-47）。
    stage.at(2_500, Msg::Onset { at: 2_500 });
    stage.advance(3_300);
    assert!(stage.calls().contains(&Call::Stop));
    stage.think(3_400, Thought::Stopped { round });
    stage.at(4_000, Msg::Quiet { at: 4_000 });
    stage.advance(30_000);
    assert_eq!(told(&stage), (1, 0));
    assert_eq!(stage.plays().len(), 1, "不接着说");
}
