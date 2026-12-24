//! 施工 LV-81：场景里一条回答只念头一段；调了工具、有话并进来以后写的是新的一条，又从头一段念起。

use super::stage::Stage;
use crate::{Entry, Msg, Thought};

/// 一轮里两条回答，各有两段；交回交去合成的句子、没念的各几个字。
fn answer(brief: bool) -> (Vec<String>, Vec<usize>) {
    let mut stage = Stage::new();
    stage.at(0, Msg::Brief(brief));
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.text(2_010, round, "我查一下。\n\nlook at logs first");
    stage.think(2_020, Thought::Next { round });
    stage.text(2_030, round, "查到了，装这个。\n\n还有别的。\n第二行。");
    stage.end(2_040, round);
    let skipped = stage.entries().into_iter().filter_map(|entry| match entry {
        Entry::Unspeakable { chars, .. } => Some(chars),
        _ => None,
    });
    (stage.synthesized(), skipped.collect())
}

#[test]
fn each_answer_of_a_round_is_spoken_up_to_its_first_blank_line_in_a_scene() {
    let (said, skipped) = answer(true);
    assert_eq!(said, ["我查一下。", "查到了，装这个。"]);
    assert_eq!(skipped, [15, 9], "空行以后的按段记");
    let (said, skipped) = answer(false);
    let all = [
        "我查一下。",
        "look at logs first",
        "查到了，装这个。",
        "还有别的。",
        "第二行。",
    ];
    assert_eq!(said, all);
    assert!(skipped.is_empty());
}
