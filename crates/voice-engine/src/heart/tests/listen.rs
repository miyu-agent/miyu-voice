//! 听这一头：一句完整的来回；认字的先后乱了交给场控的先后不乱；认字说不清楚；名字；说话人的写法和把握；开关和让它停。

use voice_floor::{Mode, Reason, To};
use voice_hear::{Confidence, Who};

use super::stage::{Call, Stage, named_config};
use crate::{Control, EngineConfig, Entry, Line, Msg, Thought};

fn ajing() -> Who {
    Who::Named("阿青".to_string())
}

/// 施工单第四节第 2 条第 1 项：片段 → 认字 → 记台本 → 对 AI 说的 → 开始一轮 → 来了两句的字 → 合成 → 按间隔播 → 播完。
#[test]
fn one_full_exchange_calls_everything_in_order() {
    let mut stage = Stage::new(named_config());
    stage.at(0, Msg::Onset { at: 0 });
    stage.at(1_500, Msg::Quiet { at: 1_500 });
    let piece = stage.piece(1_510, (0, 1_500), Some(ajing()), Confidence::Sure);
    stage.heard(1_700, piece, "小满，今天天气怎么样？", true);
    let round = stage.round();
    stage.think(1_750, Thought::Started { round });
    stage.think(
        1_800,
        Thought::Text {
            round,
            text: "今天晴天。适合".to_string(),
        },
    );
    stage.think(
        1_850,
        Thought::Text {
            round,
            text: "出门！".to_string(),
        },
    );
    stage.think(1_860, Thought::Ended { round });
    stage.synth(1_900, Ok(1_000));
    stage.synth(1_950, Ok(800));
    stage.advance(10_000);

    let expected = vec![
        Call::Recognize(1),
        Call::Record(Line {
            speaker: "阿青".to_string(),
            start: 0,
            end: 1_500,
            text: "小满，今天天气怎么样？".to_string(),
            to: To::Ai,
            reply: false,
            confidence: Confidence::Sure,
        }),
        Call::Start {
            round: 1,
            reason: Reason::Addressed,
            lines: vec!["L1".to_string()],
            mode: Mode::Active,
        },
        Call::Synthesize {
            round: 1,
            id: 1,
            text: "今天晴天。".to_string(),
        },
        Call::Synthesize {
            round: 1,
            id: 2,
            text: "适合出门！".to_string(),
        },
        Call::Play(1),
        Call::Play(2),
    ];
    assert_eq!(stage.calls(), expected);
    let timed = stage.timed();
    assert_eq!(timed[1].0, 1_700, "记台本在认完的那一刻");
    assert_eq!(timed[2].0, 1_700, "开始一轮紧跟着判断");
    let plays = stage.plays();
    // 回应说话的人：人声结束（1500）后 200～600 毫秒；第一句 1900 才合成好，所以不早于 1900。
    assert!((1_900..=2_100).contains(&plays[0].0), "{plays:?}");
    // 同一轮句和句之间：0 间隔，第一句播完（1000 毫秒）立刻播第二句。
    assert_eq!(plays[1].0, plays[0].0 + 1_000);
    assert_eq!(stage.heart.held().floor.queued, 0);
    assert_eq!(stage.heart.state(), voice_floor::State::Quiet);
}

/// 第四节第 2 条：后面的片段先认完，交给头脑（和场控）的先后仍然是片段的先后。
#[test]
fn transcripts_that_come_back_out_of_order_reach_the_floor_in_piece_order() {
    let mut stage = Stage::new(EngineConfig::default());
    let one = stage.piece(1_000, (0, 1_000), Some(ajing()), Confidence::Sure);
    let two = stage.piece(2_000, (1_200, 2_000), Some(Who::Auto(2)), Confidence::Sure);
    let three = stage.piece(3_000, (2_200, 3_000), Some(ajing()), Confidence::Sure);
    stage.heard(3_100, three, "第三段", true);
    stage.heard(3_200, two, "第二段", true);
    let records = |stage: &Stage| {
        stage
            .calls()
            .into_iter()
            .filter_map(|call| match call {
                Call::Record(line) => Some(line.text),
                _ => None,
            })
            .collect::<Vec<String>>()
    };
    assert!(records(&stage).is_empty(), "第一段还没认完，后面的不许先交");
    stage.heard(3_300, one, "第一段", true);
    assert_eq!(records(&stage), ["第一段", "第二段", "第三段"]);
    // 三段都在第一段认完的那一刻交出去，场控也照这个先后收到（判断的记录照先后）。
    let judged: Vec<String> = stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|entry| match entry {
            Entry::Judged { line, .. } => Some(line.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(judged, ["L1", "L2", "L3"]);
    // 同一段认完两次：第二次是过期的。
    stage.heard(3_400, two, "又一次", true);
    assert_eq!(records(&stage).len(), 3);
}

/// 第四节第 2 条：认字说不清楚（或者没有字）：不记台本、不开始一轮，只记一笔。
#[test]
fn an_unclear_transcript_is_not_recorded_and_starts_nothing() {
    let mut stage = Stage::new(named_config());
    let piece = stage.piece(1_000, (0, 1_000), Some(ajing()), Confidence::Sure);
    stage.heard(1_100, piece, "小满，你好", false);
    let empty = stage.piece(2_000, (1_200, 2_000), Some(ajing()), Confidence::Sure);
    stage.heard(2_100, empty, "  ", true);
    stage.advance(10_000);
    assert!(
        stage
            .calls()
            .iter()
            .all(|call| matches!(call, Call::Recognize(_))),
        "{:?}",
        stage.calls()
    );
    assert_eq!(stage.logged(|e| matches!(e, Entry::Unclear { .. })), 2);
}

/// 第四节第 2 条：配置里有名字、文字里叫到了，判断是「对 AI」；配置里没有名字，同一句话是「不确定」。
#[test]
fn a_name_from_the_config_makes_it_for_the_ai() {
    let to = |config: EngineConfig| {
        let mut stage = Stage::new(config);
        stage.say(0, "小满你说呢");
        let calls = stage.calls();
        let to = calls.iter().find_map(|call| match call {
            Call::Record(line) => Some(line.to.clone()),
            _ => None,
        });
        let started = calls.iter().any(|call| matches!(call, Call::Start { .. }));
        (to, started)
    };
    assert_eq!(to(named_config()), (Some(To::Ai), true));
    assert_eq!(to(EngineConfig::default()), (Some(To::Unsure), false));
    // 名字是同音的别的字也算叫到了（按读音比）。
    let homophone = EngineConfig {
        names: vec!["晓曼".to_string()],
        ..EngineConfig::default()
    };
    assert_eq!(to(homophone), (Some(To::Ai), true));
}

/// 第四节第 2 条第 4 项：说话人的写法；只有「确定」算把握够（AI 刚对阿青说完，阿青接话：确定的算对 AI，可能的不算）。
#[test]
fn speakers_are_written_by_name_number_or_the_unknown_mark() {
    let mut stage = Stage::new(EngineConfig::default());
    let a = stage.piece(1_000, (0, 1_000), Some(ajing()), Confidence::Sure);
    let b = stage.piece(
        2_000,
        (1_100, 2_000),
        Some(Who::Auto(3)),
        Confidence::Likely,
    );
    let c = stage.piece(3_000, (2_100, 3_000), None, Confidence::Unsure);
    for (piece, at) in [(a, 3_100), (b, 3_200), (c, 3_300)] {
        stage.heard(at, piece, "随便说说", true);
    }
    let speakers: Vec<String> = stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Record(line) => Some(line.speaker),
            _ => None,
        })
        .collect();
    assert_eq!(speakers, ["阿青", "#3", crate::UNKNOWN]);

    let reply_to_followup = |confidence: Confidence| {
        let mut stage = Stage::new(named_config());
        stage.say(0, "小满，讲个笑话");
        let round = stage.round();
        let text = "从前有座山。".to_string();
        stage.think(1_200, Thought::Text { round, text });
        stage.think(1_300, Thought::Ended { round });
        stage.synth(1_400, Ok(1_000));
        stage.advance(3_000);
        assert_eq!(stage.plays().len(), 1);
        // AI 对阿青说完了（约 2600）；阿青 4000 接话，没叫名字。
        stage.at(4_000, Msg::Onset { at: 4_000 });
        stage.at(5_000, Msg::Quiet { at: 5_000 });
        let piece = stage.piece(5_000, (4_000, 5_000), Some(ajing()), confidence);
        stage.heard(5_100, piece, "然后呢", true);
        stage.calls().into_iter().rev().find_map(|call| match call {
            Call::Record(line) => Some(line.to),
            _ => None,
        })
    };
    assert_eq!(reply_to_followup(Confidence::Sure), Some(To::Ai));
    assert_eq!(reply_to_followup(Confidence::Likely), Some(To::Unsure));
}

/// 施工 LV-84：只因为接 AI 的话判成对它说的，记一行时写明；接话的时候叫了名字、按着「对它说」的不算。
#[test]
fn a_line_that_only_follows_the_ai_is_marked() {
    let followed = |text: &str, address: bool, confidence: Confidence| {
        let mut stage = Stage::new(named_config());
        stage.say(0, "小满，讲个笑话");
        let round = stage.round();
        let said = "从前有座山。".to_string();
        stage.think(1_200, Thought::Text { round, text: said });
        stage.think(1_300, Thought::Ended { round });
        stage.synth(1_400, Ok(1_000));
        stage.advance(3_000);
        assert_eq!(stage.plays().len(), 1);
        if address {
            stage.at(3_500, Msg::Control(Control::Address(true)));
        }
        stage.at(4_000, Msg::Onset { at: 4_000 });
        stage.at(5_000, Msg::Quiet { at: 5_000 });
        let piece = stage.piece(5_000, (4_000, 5_000), Some(ajing()), confidence);
        stage.heard(5_100, piece, text, true);
        stage.calls().into_iter().rev().find_map(|call| match call {
            Call::Record(line) => Some((line.to, line.reply)),
            _ => None,
        })
    };
    let sure = Confidence::Sure;
    assert_eq!(followed("然后呢", false, sure), Some((To::Ai, true)));
    assert_eq!(followed("小满，然后呢", false, sure), Some((To::Ai, false)));
    assert_eq!(followed("然后呢", true, sure), Some((To::Ai, false)));
    let likely = followed("然后呢", false, Confidence::Likely);
    assert_eq!(likely, Some((To::Unsure, false)));
}

/// 第四节第 2 条：「对它说」打开时 AI 正在说：停下、打断这一轮；在人说话中途关掉：让听的那一头就地结束这一句。
#[test]
fn the_address_switch_reaches_the_floor() {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，讲个故事");
    let round = stage.round();
    let text = "很久很久以前。".to_string();
    stage.think(1_200, Thought::Text { round, text });
    stage.think(1_250, Thought::Ended { round });
    stage.synth(1_300, Ok(5_000));
    stage.advance(2_000);
    assert_eq!(stage.plays().len(), 1);
    stage.at(2_500, Msg::Control(Control::Address(true)));
    let calls = stage.calls();
    let tail = &calls[calls.len() - 3..];
    assert_eq!(tail[0], Call::Position);
    assert_eq!(tail[1], Call::Stop);
    assert!(matches!(tail[2], Call::Interrupt { round: r, .. } if r == round));
    // 人说话中途关掉。
    stage.at(3_000, Msg::Onset { at: 3_000 });
    stage.at(3_200, Msg::Control(Control::Address(false)));
    assert_eq!(stage.calls().last(), Some(&Call::EndUtterance));
}

/// 第四节第 2 条：「让它停」：立刻停下、打断；之后 30 秒不主动开口（不确定的语音不开始），对它说话照常回。
#[test]
fn hush_stops_and_keeps_it_quiet_but_still_answers() {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，讲个故事");
    let round = stage.round();
    let text = "很久很久以前。".to_string();
    stage.think(1_200, Thought::Text { round, text });
    stage.think(1_250, Thought::Ended { round });
    stage.synth(1_300, Ok(5_000));
    stage.advance(2_000);
    stage.at(2_500, Msg::Control(Control::Hush));
    let calls = stage.calls();
    assert_eq!(calls[calls.len() - 3..][..2], [Call::Position, Call::Stop]);
    assert!(matches!(calls.last(), Some(Call::Interrupt { .. })));
    // 不确定的语音：没有让它停时 2 秒后会给一次机会；让它停以后 30 秒内不给。
    stage.say(5_000, "今天好热啊");
    stage.advance(30_000);
    let starts = |stage: &Stage| {
        stage
            .calls()
            .iter()
            .filter(|call| matches!(call, Call::Start { .. }))
            .count()
    };
    assert_eq!(starts(&stage), 1);
    // 对它说话照常回。
    stage.say(31_000, "小满，在吗");
    assert_eq!(starts(&stage), 2);
    // 停下以后排的播：带着停下过一次，嘴的线程照常播。
    let round = stage.round();
    let text = "在的。".to_string();
    stage.think(32_200, Thought::Text { round, text });
    stage.think(32_250, Thought::Ended { round });
    stage.synth(32_300, Ok(500));
    stage.advance(34_000);
    assert_eq!(stage.plays().len(), 2);
    assert_eq!(stage.last_stops, Some(1));
}

/// 主动还是保守由心脏按「最近 5 分钟有没有第二个人声」维护，交给场控：开始一轮时的当前情况里看得到。
#[test]
fn a_second_voice_makes_the_floor_cautious() {
    let mode = |second: bool| {
        let mut stage = Stage::new(named_config());
        if second {
            let piece = stage.piece(500, (0, 400), Some(Who::Auto(2)), Confidence::Sure);
            stage.heard(600, piece, "嗯", true);
        }
        stage.say(1_000, "小满，你好");
        stage.calls().into_iter().find_map(|call| match call {
            Call::Start { mode, .. } => Some(mode),
            _ => None,
        })
    };
    assert_eq!(mode(false), Some(Mode::Active));
    assert_eq!(mode(true), Some(Mode::Cautious));
}

/// 施工 LV-55：自己开口的两种轮关掉以后（语音助手叫唤醒词才听），不确定的语音、安静了很久都不开始一轮；叫了它照常回。
#[test]
fn with_proactive_rounds_off_only_addressed_speech_starts_a_round() {
    let mut stage = Stage::new(named_config());
    stage.at(0, Msg::Control(Control::Proactive(false)));
    stage.say(1_000, "今天好热啊");
    stage.advance(120_000);
    let starts = |stage: &Stage| {
        stage
            .calls()
            .iter()
            .filter(|call| matches!(call, Call::Start { .. }))
            .count()
    };
    assert_eq!(starts(&stage), 0);
    stage.say(121_000, "小满，在吗");
    assert_eq!(starts(&stage), 1);
}
