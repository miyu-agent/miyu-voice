//! 施工 LV-11（协调方补的一条）：「安静了很久」那一轮的当前情况里安静了多久（`quiet`）：离人声结束、AI 的声音结束、上一条
//! 文字、起来、换会话里最晚的那个。原来没有人说过话、AI 也没说过话时，试用包拼出来的秒数是 0。

use crate::floor::stage::{Stage, sentence, written};
use crate::{Event, Kind, Mode, Reason};

/// 开始过的「安静了很久」的轮：时刻和 `quiet`。
fn silences(stage: &Stage) -> Vec<(u64, u64)> {
    stage
        .starts()
        .into_iter()
        .filter(|(_, start)| start.reason == Reason::Silence)
        .map(|(at, start)| (at, start.situation.quiet))
        .collect()
}

/// 从没有人说过话、AI 也没说过：从起来（头一个事件）算；那一轮一句不说，下一轮间隔翻倍，秒数照样从起来算。
#[test]
fn quiet_counts_from_the_start_when_nobody_ever_spoke() {
    let mut stage = Stage::new(21);
    stage.at(0, Event::Mode(Mode::Active));
    stage.until(40_000);
    stage.at(40_100, Event::RoundEnded { round: 1 });
    stage.until(130_000);
    assert_eq!(silences(&stage), [(40_000, 40_000), (120_100, 120_100)]);
}

/// 人说完以后：从人声结束算。
#[test]
fn quiet_counts_from_the_end_of_a_voice() {
    let mut stage = Stage::new(22);
    stage.at(1_000, Event::Onset { at: 1_000 });
    stage.at(5_000, Event::Quiet { at: 5_000 });
    stage.until(50_000);
    assert_eq!(silences(&stage), [(45_000, 40_000)]);
}

/// AI 说完以后：从 AI 的声音结束算（不是从那一条文字进来算）。
#[test]
fn quiet_counts_from_the_end_of_the_ai_voice() {
    let mut stage = Stage::new(23).player();
    stage.post(1_000, written("n1", Kind::Named));
    stage.at(1_000, sentence(1, 1, 1_000));
    stage.at(1_010, Event::RoundEnded { round: 1 });
    stage.until(45_000);
    assert_eq!(silences(&stage), [(42_000, 40_000)]);
}

/// 文字进来以后：从文字进来算（那一条引起的一轮一句不说，AI 没有声音）。
#[test]
fn quiet_counts_from_the_last_text() {
    let mut stage = Stage::new(24);
    stage.at(0, Event::Mode(Mode::Active));
    stage.post(10_000, written("p1", Kind::Plain));
    stage.at(10_100, Event::RoundEnded { round: 1 });
    stage.until(55_000);
    assert_eq!(silences(&stage), [(50_000, 40_000)]);
}

/// 换会话以后：从切换的时刻算，不报出比切换还早的安静时长。
#[test]
fn quiet_counts_from_the_switch() {
    let mut stage = Stage::new(25);
    stage.at(0, Event::Mode(Mode::Active));
    stage.at(
        30_000,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    stage.until(75_000);
    assert_eq!(silences(&stage), [(70_000, 40_000)]);
}
