//! 施工 LV-76：说到一半被人打断，那个人说了话：告诉头脑听到了哪里、后面没说出来的，再为那句话开一轮；旧的声音不再放。

use voice_floor::Reason;

use super::stage::{Call, Stage, named_config};
use crate::{Entry, Heard, Msg, RoundState, Thought};

/// 阿青叫了小满，小满回三句（各 2 秒）；第二句播了 1 秒时阿青说了一句不清楚是对谁说的。交回舞台、旧的那一轮、开口的时刻。
fn interrupted(text: &str) -> (Stage, u64, u64) {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，讲讲怎么装");
    let round = stage.round();
    stage.think(1_200, Thought::Started { round });
    let reply = "先选甲这个盘。再点一下安装按钮。最后重启一次。";
    stage.think(
        1_200,
        Thought::Text {
            round,
            text: reply.to_string(),
        },
    );
    stage.think(1_250, Thought::Ended { round });
    stage.synth_all(1_300, 2_000);
    stage.advance(2_000);
    let onset = stage.plays()[0].0 + 3_000;
    stage.at(onset, Msg::Onset { at: onset });
    let quiet = onset + 1_000;
    stage.at(quiet, Msg::Quiet { at: quiet });
    let piece = stage.piece(quiet, (onset, quiet), None, voice_hear::Confidence::Unsure);
    stage.heard(quiet + 100, piece, text, !text.is_empty());
    (stage, round, onset)
}

/// 先后：那句话记进台本，旧的一轮打断（听到了哪里含停下的那一句播到的地方），后面没说出来的，人声静够以后再开一轮，回的是那
/// 句话。停下的那一句不算没说出来；旧的三句的声音不再放。
#[test]
fn the_words_the_reach_and_the_rest_are_told_before_the_next_round() {
    let (mut stage, round, onset) = interrupted("不对，是乙不是甲");
    stage.advance(onset + 30_000);
    let calls: Vec<(u64, Call)> = stage
        .timed()
        .into_iter()
        .skip_while(|(at, _)| *at < onset + 1_000)
        .filter(|(_, call)| {
            matches!(
                call,
                Call::Record(_) | Call::Interrupt { .. } | Call::Unsaid { .. } | Call::Start { .. }
            )
        })
        .collect();
    let quiet = onset + 1_000;
    assert!(
        matches!(&calls[0], (at, Call::Record(line)) if *at == quiet + 100 && line.text == "不对，是乙不是甲")
    );
    assert_eq!(
        calls[1..3],
        [
            (
                quiet + 100,
                Call::Interrupt {
                    round,
                    heard: Heard {
                        done: vec!["先选甲这个盘。".to_string()],
                        cut: Some("再点一下".to_string()),
                    },
                }
            ),
            (
                quiet + 100,
                Call::Unsaid {
                    round,
                    texts: vec!["最后重启一次。".to_string()],
                }
            ),
        ]
    );
    assert!(
        matches!(&calls[3], (at, Call::Start { reason: Reason::CutOff, lines, .. }) if *at == quiet + 1_500 && *lines == ["L2"]),
        "{:?}",
        calls[3]
    );
    assert_eq!(calls.len(), 4);
    let plays: Vec<u64> = stage.plays().into_iter().map(|(_, id)| id).collect();
    assert_eq!(plays, [1, 2]);
    assert_eq!(
        stage.logged(|e| *e
            == Entry::Round {
                round,
                state: RoundState::Interrupted
            }),
        1
    );
}

/// 没认出字：头脑什么都没听说，旧的从停下的那一句接着放。
#[test]
fn a_voice_without_words_lets_the_old_round_go_on() {
    let (mut stage, _, onset) = interrupted("");
    stage.advance(onset + 30_000);
    let plays: Vec<u64> = stage.plays().into_iter().map(|(_, id)| id).collect();
    assert_eq!(plays, [1, 2, 2, 3]);
    assert!(
        !stage
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Interrupt { .. } | Call::Unsaid { .. }))
    );
}
