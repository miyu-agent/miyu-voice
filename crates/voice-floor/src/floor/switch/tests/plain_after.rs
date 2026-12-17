//! 施工 LV-17：换会话时带「普通的文字要离 AI 上次说完多久」。它只管普通的文字；点名的、付费的、安静了很久照旧；换到没带
//! 这个数的会话回到配置里的 4 秒；切换以前 AI 说完的时刻照新的数现算。

use crate::floor::stage::{Stage, written};
use crate::{Event, Kind, Reason};

/// 切换在 0（带 `plain_after`），点名的文字引起一轮，后端说一句 1 秒。交回舞台和 AI 说完的时刻。
fn spoken(seed: u64, plain_after: Option<u64>) -> (Stage, u64) {
    let mut stage = Stage::new(seed).player().backend(100, 1_000, 1);
    stage.at(
        0,
        Event::Switch {
            plain_after,
            speak_max: None,
        },
    );
    stage.post(1_000, written("n1", Kind::Named));
    stage.until(6_000);
    let end = stage
        .events
        .iter()
        .rev()
        .find_map(|(at, event)| matches!(event, Event::PlayEnded { .. }).then_some(*at))
        .unwrap();
    assert!(end > 2_000 && end < 6_000, "{end}");
    assert_eq!(stage.starts().len(), 1);
    (stage, end)
}

/// 开始过的轮：时刻和原因。
fn starts(stage: &Stage) -> Vec<(u64, Reason)> {
    stage
        .starts()
        .iter()
        .map(|(at, start)| (*at, start.reason))
        .collect()
}

/// 验收第 1 条：`plain_after` 是 12 秒时，AI 说完 5 秒来的普通文字到 12 秒才开一轮；没带的照 4 秒，来了就开。
#[test]
fn a_plain_text_waits_for_the_scene_number() {
    let run = |plain_after| {
        let (mut stage, end) = spoken(31, plain_after);
        stage.post(end + 5_000, written("p1", Kind::Plain));
        stage.until(end + 6_000);
        let early = stage.starts().len();
        stage.until(end + 20_000);
        (end, early, starts(&stage))
    };
    let (end, early, with) = run(Some(12_000));
    assert_eq!(early, 1);
    assert_eq!(with.len(), 2);
    assert_eq!(with[1], (end + 12_000, Reason::Plain));
    let (end, _, without) = run(None);
    assert_eq!(without[1], (end + 5_000, Reason::Plain));
}

/// 验收第 1 条：同样时刻来的点名文字、付费文字照各自原来的规则开始；什么都不来的话，「安静了很久」的那一轮也不变。
#[test]
fn named_paid_and_silence_keep_their_own_rules() {
    for kind in [Kind::Named, Kind::Paid { words: Vec::new() }] {
        let reason = if kind == Kind::Named {
            Reason::Named
        } else {
            Reason::Paid
        };
        let run = |plain_after| {
            let (mut stage, end) = spoken(32, plain_after);
            stage.post(end + 5_000, written("t1", kind.clone()));
            stage.until(end + 20_000);
            (end, starts(&stage))
        };
        let (end, with) = run(Some(12_000));
        assert_eq!(with[1], (end + 5_000, reason));
        assert_eq!(with, run(None).1);
    }
    let run = |plain_after| {
        let (mut stage, end) = spoken(33, plain_after);
        stage.until(end + 45_000);
        (end, starts(&stage))
    };
    let (end, with) = run(Some(60_000));
    assert_eq!(with[1], (end + 40_000, Reason::Silence));
    assert_eq!(with, run(None).1);
}

/// 验收第 1 条：切回没有这个数的会话以后是 4 秒。
#[test]
fn a_switch_without_the_number_goes_back_to_four_seconds() {
    let (mut stage, end) = spoken(34, Some(12_000));
    stage.at(
        end + 1_000,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    stage.post(end + 2_000, written("p1", Kind::Plain));
    stage.until(end + 20_000);
    assert_eq!(starts(&stage)[1], (end + 4_000, Reason::Plain));
}

/// 新的数从切换以前 AI 说完的时刻现算，不留着照旧的数算好的时刻。
#[test]
fn the_new_number_counts_from_the_ai_end_before_the_switch() {
    let (mut stage, end) = spoken(35, None);
    stage.at(
        end + 1_000,
        Event::Switch {
            plain_after: Some(12_000),
            speak_max: None,
        },
    );
    stage.post(end + 2_000, written("p1", Kind::Plain));
    assert_eq!(stage.floor.deadline(), Some(end + 12_000));
    stage.until(end + 20_000);
    assert_eq!(starts(&stage)[1], (end + 12_000, Reason::Plain));
}
