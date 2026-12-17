//! 施工单 LV-3 第六节：致谢没带名字会补一轮，带了不补，同一条最多补一次；名字是同音不同字时算说到了。施工 LV-36 起只看
//! 付费单位自己那一轮：别的单位的轮里说到同一个名字不算谢过（原来 LV-21 算）。

use crate::floor::stage::{Stage, paid, written};
use crate::{Event, Kind, Reason, What, Why};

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
    stage.post(0, paid("m1", &["阿青"]));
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
    // 说到名字的那一句被人声打断停下了：那时不算说到。施工 LV-47 起这一轮留着，人说完以后那一句从头再播完，算说到了，不补。
    let mut stage = Stage::new(2).player().backend(200, 3_000, 2).texts(&[
        "谢谢老板，阿青",
        "破费了",
        "阿青",
        "嗯",
    ]);
    stage.post(0, paid("m1", &["阿青"]));
    stage.at(1_200, Event::Onset { at: 1_200 });
    stage.at(3_000, Event::Quiet { at: 3_000 });
    stage.until(60_000);
    let reasons: Vec<Reason> = stage
        .starts()
        .iter()
        .map(|(_, start)| start.reason)
        .collect();
    assert_eq!(reasons[..1], [Reason::Paid], "{reasons:?}");
    assert!(!reasons.contains(&Reason::Thanks), "{reasons:?}");
    let ids: Vec<u64> = stage.plays().iter().map(|(_, id)| *id).collect();
    assert_eq!(ids[..3], [1, 1, 2], "说到名字的那一句从头再播");
}

/// 原来施工 LV-21 乙的场景（施工 LV-36 起规则变了）：一条普通文字先引起一轮（后端每句 `length` 毫秒、一共 `count` 句，照 `texts` 说），付费的文字（必须说到
/// `words`）在那一轮开始以后 `after` 毫秒写进来。交回开始过的轮的原因。
fn paid_after_plain(
    length: u64,
    count: u64,
    texts: &[&str],
    after: u64,
    words: &[&str],
) -> Vec<Reason> {
    let mut stage = Stage::new(3)
        .player()
        .backend(200, length, count)
        .texts(texts);
    stage.post(0, written("t1", Kind::Plain));
    let first = stage.starts()[0].0;
    stage.post(first + after, paid("m1", words));
    stage.until(40_000);
    stage
        .starts()
        .iter()
        .map(|(_, start)| start.reason)
        .collect()
}

#[test]
fn a_name_said_in_another_units_round_does_not_count_for_the_paid_one() {
    // 原来（施工 LV-21）：一轮进行当中写进来，这一轮说到了名字，付费的那一轮没说名字也不补。施工 LV-36：正在播的那一轮
    // 是另一个单位，它说到同一个名字只是巧合；付费单位自己那一轮（「一」「二」）没说到名字，照旧补。
    let reasons = paid_after_plain(
        1_000,
        2,
        &["谢谢阿青😀", "破费了", "一", "二"],
        100,
        &["阿青"],
    );
    assert_eq!(reasons, [Reason::Plain, Reason::Paid, Reason::Thanks]);
}

#[test]
fn a_paid_text_not_thanked_in_that_round_is_still_made_up_for() {
    // 这一轮的回答没有名字：照旧补。
    let reasons = paid_after_plain(1_000, 2, &["你好", "嗯", "一", "二"], 100, &["阿青"]);
    assert_eq!(reasons, [Reason::Plain, Reason::Paid, Reason::Thanks]);
    // 两个词只说了一个：照旧补。
    let reasons = paid_after_plain(
        1_000,
        2,
        &["谢谢阿青", "破费了", "一", "二"],
        100,
        &["阿青", "小白"],
    );
    assert_eq!(reasons, [Reason::Plain, Reason::Paid, Reason::Thanks]);
}

#[test]
fn a_paid_text_written_between_rounds_is_handled_as_before() {
    // 上一轮说过这个名字，可是文字是那一轮收尾以后才来的：照旧补。
    let reasons = paid_after_plain(
        1_000,
        2,
        &["谢谢阿青", "破费了", "一", "二"],
        10_000,
        &["阿青"],
    );
    assert_eq!(reasons, [Reason::Plain, Reason::Paid, Reason::Thanks]);
}

#[test]
fn only_what_was_said_after_it_arrived_while_the_backend_was_running_counts() {
    // 后端已经说结束了、还在播最后一句时来的：照旧补（名字在那以后才播完也不算；施工 LV-36 起别的轮里说的一律不算）。
    let reasons = paid_after_plain(
        1_000,
        2,
        &["你好", "谢谢阿青", "一", "二"],
        1_000,
        &["阿青"],
    );
    assert_eq!(reasons, [Reason::Plain, Reason::Paid, Reason::Thanks]);
    // 说到名字的那一句在文字来以前就播完了：不算谢过它，照旧补。
    let mut texts = vec!["谢谢阿青"];
    texts.extend(["嗯"; 11]);
    let reasons = paid_after_plain(100, 10, &texts, 1_500, &["阿青"]);
    assert_eq!(reasons, [Reason::Plain, Reason::Paid, Reason::Thanks]);
}
