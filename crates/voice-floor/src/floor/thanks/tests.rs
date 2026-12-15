//! 施工单 LV-3 第六节：致谢没带名字会补一轮，带了不补，同一条最多补一次；名字是同音不同字时算说到了。

use crate::floor::stage::{Stage, paid};
use crate::{Event, Reason, What, Why};

/// 一条付费的文字（必须说到「阿青」），回它的那一轮说 `texts` 这几句；补的那一轮说 `again`。交回开始过的轮的原因。
fn thank(texts: &[&str], again: &[&str]) -> (Stage, Vec<Reason>) {
    let mut texts: Vec<&str> = texts.to_vec();
    texts.extend_from_slice(again);
    let count = u64::try_from(texts.len()).unwrap_or(0);
    // 后端每一轮出的句子数一样：第一轮用前面那几句，补的那一轮用后面那几句。为了简单，两轮都出同样多句。
    let per_round = count / 2;
    let mut stage = Stage::new(1)
        .player()
        .backend(200, 1_000, per_round)
        .texts(&texts);
    stage.at(0, paid("m1", &["阿青"]));
    stage.until(60_000);
    let reasons = stage
        .starts()
        .iter()
        .map(|(_, start)| start.reason)
        .collect();
    (stage, reasons)
}

#[test]
fn thanks_without_the_name_get_one_more_round_and_with_it_none() {
    let (_, reasons) = thank(&["谢谢阿青的支持", "破费了"], &["一", "二"]);
    assert_eq!(reasons[..1], [Reason::Paid]);
    assert!(!reasons.contains(&Reason::Thanks), "{reasons:?}");
    let (stage, reasons) = thank(&["谢谢老板", "破费了"], &["阿青太好了", "嗯"]);
    assert_eq!(reasons[..2], [Reason::Paid, Reason::Thanks]);
    let thanks = &stage.starts()[1].1;
    assert_eq!(thanks.lines, ["m1"]);
    assert!(
        stage
            .notes()
            .iter()
            .any(|(_, note)| note.what == What::Owe(1) && note.why == Why::Missing)
    );
}

#[test]
fn the_same_paid_text_is_made_up_for_at_most_once() {
    // 补的那一轮也没说到名字：不再补第二次。
    let (_, reasons) = thank(&["谢谢老板", "破费了"], &["谢谢", "破费了"]);
    let thanks = reasons
        .iter()
        .filter(|reason| **reason == Reason::Thanks)
        .count();
    assert_eq!(thanks, 1, "{reasons:?}");
}

#[test]
fn a_name_said_with_different_characters_of_the_same_sound_counts() {
    // 「阿清」和「阿青」读音一样。
    let (_, reasons) = thank(&["谢谢阿清", "破费了"], &["一", "二"]);
    assert!(!reasons.contains(&Reason::Thanks), "{reasons:?}");
}

#[test]
fn only_sentences_that_were_fully_played_count() {
    // 说到名字的那一句被人声打断停下了：不算说到，补一轮。
    let mut stage = Stage::new(2).player().backend(200, 3_000, 2).texts(&[
        "谢谢老板，阿青",
        "破费了",
        "阿青",
        "嗯",
    ]);
    stage.at(0, paid("m1", &["阿青"]));
    stage.at(1_200, Event::Onset { at: 1_200 });
    stage.at(3_000, Event::Quiet { at: 3_000 });
    stage.until(60_000);
    let reasons: Vec<Reason> = stage
        .starts()
        .iter()
        .map(|(_, start)| start.reason)
        .collect();
    assert_eq!(reasons[..2], [Reason::Paid, Reason::Thanks]);
}
