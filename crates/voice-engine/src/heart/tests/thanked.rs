//! 原来施工 LV-21 乙（经过心脏）：付费的文字在一轮进行当中写进来、这一轮的回答说到了名字，下一轮（付费的那一轮）不说名字也
//! 不补谢。施工 LV-36 起删了这条：正在播的那一轮是另一个单位，说到同一个名字只是巧合，付费单位自己那一轮没说到就补。场控里
//! 的规则另有单元测试（`voice-floor` 的 `thanks/tests.rs`）。

use voice_floor::{Kind, Reason, Written};

use super::stage::{Call, Stage, named_config};
use crate::{Msg, Thought};

fn written(stage: &mut Stage, at: u64, id: &str, kind: Kind) {
    let written = Written {
        id: id.to_string(),
        from: "样本观众".to_string(),
        text: "随便".to_string(),
        kind,
    };
    stage.post(at, Msg::Written(written));
}

/// 一条普通文字引起第一轮；付费的文字在它进行当中写进来；第一轮说 `first`，之后每一轮都说「好的。」。交回开始过的轮的原因。
fn reasons(first: &str) -> Vec<Reason> {
    let mut stage = Stage::new(named_config());
    written(&mut stage, 1_000, "T1", Kind::Plain);
    let round = stage.round();
    stage.think(1_100, Thought::Started { round });
    let words = vec!["阿青".to_string()];
    written(&mut stage, 1_150, "P1", Kind::Paid { words });
    for (round, text) in [(1, first), (2, "好的。"), (3, "好的。")] {
        let at = stage.now.max(1_200);
        if stage.round() != round {
            break;
        }
        stage.think(
            at,
            Thought::Text {
                round,
                text: text.to_string(),
            },
        );
        stage.think(at + 10, Thought::Ended { round });
        stage.synth_all(at + 20, 1_000);
        stage.advance(at + 30_000);
    }
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Start { reason, .. } => Some(reason),
            _ => None,
        })
        .collect()
}

#[test]
fn a_name_said_in_another_round_does_not_count_for_the_paid_one() {
    assert_eq!(
        reasons("谢谢阿青的留言😀"),
        [Reason::Plain, Reason::Paid, Reason::Thanks]
    );
    assert_eq!(
        reasons("弹幕挺热闹的。"),
        [Reason::Plain, Reason::Paid, Reason::Thanks]
    );
}
