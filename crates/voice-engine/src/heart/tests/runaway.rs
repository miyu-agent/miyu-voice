//! 施工 LV-19：一轮里连着 4 次模型的回答只有工具调用、没有要说的句子，不是主人直接说的轮就收住（叫头脑收住，不是打断）；
//! 交过一句要说的话清零（被禁词拿掉的、朗读工具交来的也算）；主人直接说的轮不收。收住的一轮不是「它选择不说」（不翻倍），
//! 回过的那几条不再回，付费的不补谢；下一条普通文字照平常的间隔开新的一轮。

use voice_floor::{Kind, Reason, What, Written};

use super::stage::{Call, Stage, named_config};
use crate::{Clip, Entry, Msg, RoundState, Stale, Thought};

fn written(stage: &mut Stage, at: u64, id: &str, kind: Kind) {
    let written = Written {
        id: id.to_string(),
        from: "样本观众".to_string(),
        text: "随便".to_string(),
        kind,
    };
    stage.at(at, Msg::Written(written));
}

/// 一次只有工具调用的回答：`calls` 个工具在 `at` 开始，100 毫秒后都回来。交回下一次回答可以开始的时间。
fn reply(stage: &mut Stage, at: u64, round: u64, calls: usize) -> u64 {
    for _ in 0..calls {
        stage.think(at, Thought::ToolStarted { round });
    }
    for _ in 0..calls {
        stage.think(at + 100, Thought::ToolReturned { round });
    }
    at + 200
}

/// 连着 `count` 次只有一个工具调用的回答。
fn replies(stage: &mut Stage, mut at: u64, round: u64, count: usize) -> u64 {
    for _ in 0..count {
        at = reply(stage, at, round, 1);
    }
    at
}

fn text(stage: &mut Stage, at: u64, round: u64, text: &str) {
    let text = text.to_string();
    stage.think(at, Thought::Text { round, text });
}

fn cancels(stage: &Stage) -> Vec<u64> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Cancel(round) => Some(round),
            _ => None,
        })
        .collect()
}

fn interrupts(stage: &Stage) -> usize {
    stage
        .calls()
        .iter()
        .filter(|call| matches!(call, Call::Interrupt { .. }))
        .count()
}

fn runaways(stage: &Stage) -> Vec<(u64, u32)> {
    stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|entry| match entry {
            Entry::Runaway { round, steps } => Some((*round, *steps)),
            _ => None,
        })
        .collect()
}

fn starts(stage: &Stage) -> Vec<(u64, Reason, Vec<String>)> {
    stage
        .timed()
        .into_iter()
        .filter_map(|(at, call)| match call {
            Call::Start { reason, lines, .. } => Some((at, reason, lines)),
            _ => None,
        })
        .collect()
}

/// 头一轮以后开始的轮：原因和回的行。
fn later_starts(stage: &Stage) -> Vec<(Reason, Vec<String>)> {
    starts(stage)
        .into_iter()
        .skip(1)
        .map(|(_, reason, lines)| (reason, lines))
        .collect()
}

fn doubled(stage: &Stage) -> usize {
    stage.logged(|e| matches!(e, Entry::Floor(note) if matches!(note.what, What::Double(..))))
}

/// 一条普通文字在 1000 开了一轮，头脑说开始了。交回舞台和轮的编号。
fn plain_round() -> (Stage, u64) {
    let mut stage = Stage::new(named_config());
    written(&mut stage, 1_000, "T1", Kind::Plain);
    let round = stage.round();
    stage.think(1_100, Thought::Started { round });
    (stage, round)
}

#[test]
fn four_tool_only_replies_cancel_a_round_that_is_not_direct() {
    let (mut stage, round) = plain_round();
    let at = replies(&mut stage, 1_200, round, 3);
    assert!(cancels(&stage).is_empty());
    assert!(runaways(&stage).is_empty());
    stage.think(at, Thought::ToolStarted { round });
    assert_eq!(cancels(&stage), [round]);
    assert_eq!(interrupts(&stage), 0, "收住不是打断：不记听到了哪里");
    assert_eq!(runaways(&stage), [(round, 4)]);
    let interrupted = |e: &Entry| matches!(e, Entry::Round { state: RoundState::Interrupted, round: r } if *r == round);
    assert_eq!(stage.logged(interrupted), 1);
    assert_eq!(
        stage.logged(|e| matches!(
            e,
            Entry::Round {
                state: RoundState::Silent,
                ..
            }
        )),
        0
    );
    assert_eq!(doubled(&stage), 0);
    assert!(
        !stage
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Unsaid { .. }))
    );
    // 后端迟到的事件都过期：不再开新的一轮，不再数。
    stage.think(at + 100, Thought::ToolReturned { round });
    text(&mut stage, at + 150, round, "迟到的一句。");
    stage.think(at + 200, Thought::Ended { round });
    stage.advance(at + 60_000);
    // 之后只有安静了很久的那一轮（40 秒），T1 不再回。
    assert_eq!(later_starts(&stage), [(Reason::Silence, Vec::new())]);
    assert_eq!(cancels(&stage), [round]);
    assert!(
        stage
            .calls()
            .iter()
            .all(|call| !matches!(call, Call::Synthesize { .. }))
    );
    assert!(stage.logged(|e| matches!(e, Entry::Stale { what: Stale::Brain })) >= 3);
}

/// 3 次工具以后说了一句（和工具在同一次回答里），再 3 次工具：清零了，不收；再来一次才到 4。
#[test]
fn a_sentence_resets_the_count() {
    let (mut stage, round) = plain_round();
    let at = replies(&mut stage, 1_200, round, 3);
    text(&mut stage, at, round, "我查一下。");
    let at = reply(&mut stage, at + 50, round, 1);
    let at = replies(&mut stage, at, round, 3);
    assert!(cancels(&stage).is_empty());
    assert!(runaways(&stage).is_empty());
    reply(&mut stage, at, round, 1);
    assert_eq!(cancels(&stage), [round]);
    assert_eq!(runaways(&stage), [(round, 4)]);
}

/// 半句话（没有句号）在开始用工具时切出来，也算说了。
#[test]
fn half_a_sentence_before_the_tool_counts_as_speech() {
    let (mut stage, round) = plain_round();
    let mut at = 1_200;
    for _ in 0..6 {
        text(&mut stage, at, round, "稍等");
        at = reply(&mut stage, at + 10, round, 1);
    }
    assert!(cancels(&stage).is_empty());
}

/// 被禁词拿掉的那一句也算说了（施工 LV-14 的那种）。
#[test]
fn a_withheld_sentence_resets_the_count_too() {
    let (mut stage, round) = plain_round();
    stage.at(1_150, Msg::Banned(vec!["样本禁词".to_string()]));
    let at = replies(&mut stage, 1_200, round, 3);
    text(&mut stage, at, round, "样本禁词。");
    let at = reply(&mut stage, at + 50, round, 1);
    replies(&mut stage, at, round, 3);
    assert!(cancels(&stage).is_empty());
    assert_eq!(stage.logged(|e| matches!(e, Entry::Withheld { .. })), 1);
}

/// 朗读工具交来的语音也算说了。调朗读工具的那一次回答在语音到以前按「只有工具」数（语音在工具回来以后才到）。
#[test]
fn a_voice_resets_the_count() {
    let (mut stage, round) = plain_round();
    let at = replies(&mut stage, 1_200, round, 2);
    let at = reply(&mut stage, at, round, 1);
    let clip = Clip {
        audio: vec![1],
        duration: 500,
    };
    let text = "好的。".to_string();
    stage.at(at, Msg::Voice { round, text, clip });
    replies(&mut stage, at + 50, round, 3);
    assert!(cancels(&stage).is_empty());
}

/// 一次回答里的几个工具调用算一次。
#[test]
fn tool_calls_in_one_reply_count_once() {
    let (mut stage, round) = plain_round();
    let mut at = 1_200;
    for _ in 0..3 {
        at = reply(&mut stage, at, round, 3);
    }
    assert!(cancels(&stage).is_empty());
    reply(&mut stage, at, round, 2);
    assert_eq!(runaways(&stage), [(round, 4)]);
}

/// 主人直接对它说的轮（头脑报了 `Direct`）10 次也不收；同样的一轮没报的，到 4 次就收。
#[test]
fn a_direct_round_is_never_cancelled() {
    for direct in [true, false] {
        let mut stage = Stage::new(named_config());
        stage.say(0, "小满，查一下");
        let round = stage.round();
        stage.think(1_150, Thought::Started { round });
        if direct {
            stage.think(1_160, Thought::Direct { round });
        }
        replies(&mut stage, 1_200, round, 10);
        let expected: &[u64] = if direct { &[] } else { &[round] };
        assert_eq!(cancels(&stage), expected, "direct = {direct}");
        assert_eq!(runaways(&stage).len(), usize::from(!direct));
    }
}

/// 收住以后：间隔没有翻倍，下一条普通文字照平常的规则开了新的一轮，回的只有它。施工 LV-36 起普通文字只看离 AI 上次说完
/// 多久（原来还看离这一种上一轮结束 4 秒，那时在收住以后 4 秒开）；这一轮没出过声，文字来了就开。
#[test]
fn after_a_cancel_the_next_plain_text_waits_the_usual_gap() {
    let (mut stage, round) = plain_round();
    let at = replies(&mut stage, 1_200, round, 4);
    let cancelled = at - 200;
    assert_eq!(cancels(&stage), [round]);
    written(&mut stage, cancelled + 1_000, "T2", Kind::Plain);
    stage.advance(cancelled + 20_000);
    let starts = starts(&stage);
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(starts[1].0, cancelled + 1_000);
    assert_eq!(starts[1].1, Reason::Plain);
    assert_eq!(starts[1].2, ["T2"]);
    assert_eq!(doubled(&stage), 0);
    // 新的一轮照常说。
    let next = stage.round();
    text(&mut stage, cancelled + 4_100, next, "第二条看到了。");
    stage.think(cancelled + 4_200, Thought::Ended { round: next });
    stage.synth_all(cancelled + 4_300, 800);
    stage.advance(cancelled + 8_000);
    assert_eq!(stage.plays().len(), 1);
}

/// 付费的文字开的一轮被收住：不补谢（引起它的那一条不再回）。
#[test]
fn a_cancelled_paid_round_is_not_followed_up() {
    let mut stage = Stage::new(named_config());
    let paid = Kind::Paid {
        words: vec!["样本观众".to_string()],
    };
    written(&mut stage, 1_000, "P1", paid);
    let round = stage.round();
    stage.think(1_100, Thought::Started { round });
    replies(&mut stage, 1_200, round, 4);
    assert_eq!(cancels(&stage), [round]);
    stage.advance(60_000);
    assert_eq!(later_starts(&stage), [(Reason::Silence, Vec::new())]);
}

/// 场控那边已经没有这一轮了（等工具太久、当作结束了），引擎照样收住：叫头脑收住，后面的事件过期。
#[test]
fn a_round_the_floor_already_dropped_is_still_cancelled() {
    let mut config = named_config();
    config.floor.round_idle = 2_000;
    let mut stage = Stage::new(config);
    written(&mut stage, 1_000, "T1", Kind::Plain);
    let round = stage.round();
    stage.think(1_100, Thought::Started { round });
    stage.think(1_200, Thought::ToolStarted { round });
    stage.advance(5_000);
    let finished = |e: &Entry| matches!(e, Entry::Floor(note) if note.what == What::Finish(round));
    assert_eq!(stage.logged(finished), 1, "场控当作结束了");
    stage.think(5_000, Thought::ToolReturned { round });
    replies(&mut stage, 5_100, round, 3);
    assert_eq!(cancels(&stage), [round]);
    assert_eq!(interrupts(&stage), 0);
    text(&mut stage, 6_000, round, "迟到的一句。");
    assert!(
        stage
            .calls()
            .iter()
            .all(|call| !matches!(call, Call::Synthesize { .. }))
    );
}
