//! 说这一头：一个字一个字来和整段来切出来的句子相同；没有可念的不合成；压低、恢复、800 毫秒打断和听到了哪里；
//! 打断以后晚到的结果不出声；合成失败；头脑先说结束、句子后合成完也照先后播。

use super::stage::{Call, Stage, named_config};
use crate::{Clip, Entry, Heard, Msg, Speakable, Spoken, Stale, Thought};

/// 阿青叫了名字，开始一轮，交回轮的编号（人声 0～1000，第 1100 毫秒开始）。
fn begin(stage: &mut Stage) -> u64 {
    stage.say(0, "小满，说点什么");
    stage.round()
}

fn text(stage: &mut Stage, at: u64, round: u64, text: &str) {
    let text = text.to_string();
    stage.think(at, Thought::Text { round, text });
}

fn synthesized(stage: &Stage) -> Vec<String> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Synthesize { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

fn unsaid(stage: &Stage) -> Vec<String> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Unsaid { texts, .. } => Some(texts),
            _ => None,
        })
        .flatten()
        .collect()
}

/// 第四节第 2 条第 2 项：字一个字一个字来的，和整段一次来的，合成的句子相同；代码块、表格、中英文句号各有一个。
#[test]
fn one_character_at_a_time_or_all_at_once_gives_the_same_sentences() {
    let whole =
        "先看代码：\n```\nlet a = 1。\n```\n| 甲 | 乙 |\n| 一。 | 二 |\n好的。Then go. 最后";
    let run = |pieces: Vec<String>| {
        let mut stage = Stage::new(named_config());
        let round = begin(&mut stage);
        for (index, piece) in pieces.iter().enumerate() {
            let at = 1_200 + u64::try_from(index).unwrap();
            text(&mut stage, at, round, piece);
        }
        stage.think(20_000, Thought::Ended { round });
        synthesized(&stage)
    };
    let at_once = run(vec![whole.to_string()]);
    let one_by_one = run(whole.chars().map(String::from).collect());
    assert_eq!(
        at_once,
        [
            "先看代码：",
            "```\nlet a = 1。\n```",
            "| 甲 | 乙 |\n| 一。 | 二 |\n好的。",
            "Then go.",
            "最后",
        ]
    );
    assert_eq!(one_by_one, at_once);
}

/// 第四节第 2 条第 3 项：「念得出来」说没有可念的：那一句不合成，后面的照常合成、照常播。
#[test]
fn a_sentence_with_nothing_to_say_is_not_synthesized() {
    let speakable: Speakable =
        Box::new(|text: &str| (!text.contains("```")).then(|| text.replace("**", "")));
    let mut stage = Stage::with(named_config(), speakable);
    let round = begin(&mut stage);
    text(
        &mut stage,
        1_200,
        round,
        "先说**一句**。\n```\nx\n```\n后面照常。",
    );
    stage.think(1_300, Thought::Ended { round });
    assert_eq!(synthesized(&stage), ["先说一句。", "后面照常。"]);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Unspeakable { .. })), 1);
    stage.synth_all(1_400, 500);
    stage.advance(10_000);
    assert_eq!(
        stage.plays().iter().map(|p| p.1).collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(unsaid(&stage).is_empty());
}

/// 第四节第 2 条第 4 项：播第一句时有人开口又停，嘴收到的音量先是 0.25 再是 1.0；第二句播了一半。交回舞台、轮、第一句开播的
/// 时间。施工 LV-62：剩下 500 毫秒以上时开口就停、不压低；这里看压低，所以开口从第一句播了 200 毫秒改到播了 700 毫秒（剩
/// 300 毫秒），人声结束从 500 改到 900。
fn second_sentence_playing() -> (Stage, u64, u64) {
    let mut stage = Stage::new(named_config());
    let round = begin(&mut stage);
    text(
        &mut stage,
        1_200,
        round,
        "今天天气很好。😀我们去公园散步吧好吗？",
    );
    stage.think(1_250, Thought::Ended { round });
    stage.synth(1_300, Ok(1_000));
    stage.synth(1_300, Ok(2_000));
    stage.advance(1_700);
    let first = stage.plays()[0].0;
    stage.at(first + 700, Msg::Onset { at: first + 700 });
    stage.at(first + 900, Msg::Quiet { at: first + 900 });
    let volumes: Vec<f32> = stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Volume(volume) => Some(volume),
            _ => None,
        })
        .collect();
    assert_eq!(volumes, [0.25, 1.0]);
    stage.advance(first + 1_000);
    assert_eq!(stage.plays()[1], (first + 1_000, 2));
    // 第二句播了 500 毫秒；嘴说播到 1000 毫秒（场控自己按时间算是 1300）。
    *stage.position.lock().unwrap() = Some(1_000);
    (stage, round, first)
}

/// 施工 LV-47：第二句播着时有人开口持续到 800 毫秒：停嘴，但不打断、不告诉头脑听到了哪里；字幕记「留着」。人说完以后（没有
/// 判断，等 3 秒）第二句用留着的声音从头再播，不重新合成；被停的那次嘴晚报的「停了」认出来丢掉。施工 LV-62：嘴在开口时就停、
/// 不压低（原来是先压低、800 毫秒时才停），800 毫秒时场控留着这一轮。
#[test]
fn a_hold_at_onset_and_a_park_at_800_ms_keep_the_sentence_for_later() {
    let (mut stage, round, first) = second_sentence_playing();
    stage.at(first + 1_500, Msg::Onset { at: first + 1_500 });
    let calls = stage.calls();
    assert_eq!(calls.last(), Some(&Call::Stop), "开口就停");
    assert_eq!(
        calls
            .iter()
            .filter(|call| **call == Call::Volume(0.25))
            .count(),
        1
    );
    stage.advance(first + 2_300);
    assert_eq!(stage.calls().len(), calls.len(), "800 毫秒时嘴上没有别的事");
    assert_eq!(stage.logged(|e| *e == Entry::Held { round, id: 2 }), 1);
    assert_eq!(
        stage.logged(
            |e| matches!(e, Entry::Floor(note) if note.what == voice_floor::What::Park(round))
        ),
        1
    );
    stage.at(first + 2_310, Msg::Mouth(Spoken::Stopped { id: 2 }));
    stage.at(first + 3_000, Msg::Quiet { at: first + 3_000 });
    stage.advance(first + 20_000);
    let ids: Vec<u64> = stage.plays().iter().map(|(_, id)| *id).collect();
    assert_eq!(ids, [1, 2, 2]);
    assert_eq!(synthesized(&stage).len(), 2, "不重新合成");
    assert!(
        !stage
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Interrupt { .. } | Call::Unsaid { .. }))
    );
    assert_eq!(
        stage.logged(|e| matches!(
            e,
            Entry::Said {
                id: 2,
                finished: true,
                ..
            }
        )),
        1,
        "重播的那一次播完了"
    );
}

/// 施工 LV-62 验收第 2 条：第二句播着时有人开口就停，人声 300 毫秒就结束（短的一声）：300 毫秒以后第二句用同一段声音从头
/// 再播（不重新合成、不留着、不打断）；字幕记一次「留着」、两次「开始播」，重播的那一次播完。嘴晚报的被停的那次「停了」在重播
/// 开始以后才到：认出来丢掉，不把重播的那一次当成停了。
#[test]
fn a_short_blip_replays_the_held_sentence_from_the_start() {
    let mut stage = Stage::new(named_config()).manual_mouth();
    let round = begin(&mut stage);
    text(
        &mut stage,
        1_200,
        round,
        "今天天气很好。我们去公园散步吧好吗？",
    );
    stage.think(1_250, Thought::Ended { round });
    stage.synth(1_300, Ok(1_000));
    stage.synth(1_300, Ok(2_000));
    stage.advance(1_700);
    let first = stage.plays()[0].0;
    stage.at(first, Msg::Mouth(Spoken::Started { id: 1 }));
    stage.at(first + 1_000, Msg::Mouth(Spoken::Ended { id: 1 }));
    assert_eq!(stage.plays()[1], (first + 1_000, 2));
    stage.at(first + 1_000, Msg::Mouth(Spoken::Started { id: 2 }));
    stage.at(first + 1_500, Msg::Onset { at: first + 1_500 });
    assert_eq!(stage.calls().last(), Some(&Call::Stop));
    stage.at(first + 1_800, Msg::Quiet { at: first + 1_800 });
    stage.advance(first + 2_099);
    assert_eq!(stage.plays().len(), 2);
    stage.advance(first + 2_100);
    assert_eq!(stage.plays()[2], (first + 2_100, 2));
    stage.at(first + 2_100, Msg::Mouth(Spoken::Started { id: 2 }));
    // 被停的那次播放晚到的报告。
    stage.at(first + 2_150, Msg::Mouth(Spoken::Stopped { id: 2 }));
    assert_eq!(
        stage.logged(|e| *e == Entry::Stale { what: Stale::Mouth }),
        1
    );
    stage.at(first + 4_100, Msg::Mouth(Spoken::Ended { id: 2 }));
    stage.advance(first + 20_000);
    let clips: Vec<&Clip> = stage
        .clips
        .iter()
        .filter(|(id, _)| *id == 2)
        .map(|(_, clip)| clip)
        .collect();
    assert_eq!(clips.len(), 2, "同一句的声音放了两次");
    assert!(clips[0] == clips[1], "第二次是整段，从头");
    assert_eq!(clips[1].duration, 2_000);
    assert_eq!(synthesized(&stage).len(), 2, "不重新合成");
    assert_eq!(stage.logged(|e| *e == Entry::Held { round, id: 2 }), 1);
    assert_eq!(
        stage.logged(|e| matches!(e, Entry::Saying { id: 2, .. })),
        2
    );
    assert_eq!(
        stage.logged(|e| matches!(
            e,
            Entry::Said {
                id: 2,
                finished: true,
                ..
            }
        )),
        1,
        "重播的那一次播完了"
    );
    assert_eq!(
        stage.logged(|e| matches!(
            e,
            Entry::Said {
                id: 2,
                finished: false,
                ..
            }
        )),
        0
    );
    assert!(!stage.calls().iter().any(|call| matches!(
        call,
        Call::Interrupt { .. } | Call::Unsaid { .. } | Call::Volume(_)
    )));
    assert_eq!(
        stage.logged(
            |e| matches!(e, Entry::Floor(note) if matches!(note.what, voice_floor::What::Park(_)))
        ),
        0
    );
    assert_eq!(
        stage.logged(|e| *e
            == Entry::Round {
                round,
                state: crate::RoundState::Ended
            }),
        1
    );
}

/// 「让它停」照旧：先问嘴播到哪里、再停，头脑收到打断：第一句完整，第二句按嘴说的播了一半（1000 / 2000），文字按字符取到
/// 一半；嘴晚报的「播完了」不交给场控，也不会再播。
#[test]
fn a_hush_mid_sentence_tells_the_brain_what_was_heard() {
    let (mut stage, round, first) = second_sentence_playing();
    stage.at(first + 1_500, Msg::Control(crate::Control::Hush));
    let calls = stage.calls();
    let tail = &calls[calls.len() - 3..];
    assert_eq!(
        tail,
        [
            Call::Position,
            Call::Stop,
            Call::Interrupt {
                round,
                heard: Heard {
                    done: vec!["今天天气很好。".to_string()],
                    cut: Some("😀我们去公园".to_string()),
                },
            },
        ]
    );
    stage.at(first + 1_500, Msg::Mouth(Spoken::Ended { id: 2 }));
    stage.advance(first + 20_000);
    assert_eq!(stage.plays().len(), 2);
    assert!(stage.logged(|e| *e == Entry::Stale { what: Stale::Mouth }) >= 1);
}

/// 第四节第 2 条第 5 项：打断以后合成线程还排着的句子不再出声：晚到的合成结果、头脑晚交来的字、嘴晚报的播完都丢掉，
/// 头脑收到「没说出来」。
#[test]
fn after_an_interrupt_late_results_make_no_sound() {
    let mut stage = Stage::new(named_config());
    let round = begin(&mut stage);
    text(&mut stage, 1_200, round, "第一句。第二句。第三句。");
    stage.think(1_250, Thought::Ended { round });
    assert_eq!(synthesized(&stage).len(), 3);
    stage.synth(1_300, Ok(3_000));
    stage.advance(1_700);
    assert_eq!(stage.plays().len(), 1);
    stage.at(2_000, Msg::Control(crate::Control::Hush));
    let calls = stage.calls();
    assert!(calls.contains(&Call::Unsaid {
        round,
        texts: vec!["第二句。".to_string(), "第三句。".to_string()],
    }));
    assert_eq!(calls.last(), Some(&Call::Forget(round)));
    let before = calls.len();
    // 晚到的：合成好的第二句、头脑的字、第一句的播完。
    let clip = Clip {
        audio: vec![1, 2, 3],
        duration: 500,
    };
    let late = Msg::Synthesized {
        round,
        id: 2,
        result: Ok(clip),
    };
    stage.at(2_100, late);
    text(&mut stage, 2_200, round, "第四句。还有");
    stage.at(2_300, Msg::Mouth(Spoken::Ended { id: 1 }));
    stage.advance(60_000);
    let after: Vec<Call> = stage.calls().split_off(before);
    assert!(
        after
            .iter()
            .all(|call| !matches!(call, Call::Play(_) | Call::Synthesize { .. })),
        "{after:?}"
    );
    assert_eq!(stage.plays().len(), 1);
    for what in [Stale::Synthesized, Stale::Brain, Stale::Mouth] {
        assert!(
            stage.logged(|e| *e == Entry::Stale { what }) >= 1,
            "{what:?}"
        );
    }
}

/// 第四节第 2 条第 6 项：合成失败一句：跳过（记一笔、告诉头脑没说出来），后面照常播。
#[test]
fn a_failed_synthesis_is_skipped_and_the_rest_plays() {
    let mut stage = Stage::new(named_config());
    let round = begin(&mut stage);
    text(&mut stage, 1_200, round, "一。二。三。");
    stage.think(1_250, Thought::Ended { round });
    stage.synth(1_300, Ok(500));
    stage.synth(1_300, Err("合成服务出错"));
    stage.synth(1_300, Ok(500));
    stage.advance(10_000);
    assert_eq!(
        stage.plays().iter().map(|p| p.1).collect::<Vec<_>>(),
        [1, 3]
    );
    assert_eq!(unsaid(&stage), ["二。"]);
    assert_eq!(stage.logged(|e| matches!(e, Entry::SynthFailed { .. })), 1);
    assert_eq!(stage.heart.state(), voice_floor::State::Quiet);
}

/// 「连着」失败才算：中间成功一句，失败的次数从头数。
#[test]
fn a_success_in_between_resets_the_failure_count() {
    let mut stage = Stage::new(named_config());
    let round = begin(&mut stage);
    text(&mut stage, 1_200, round, "一。二。三。四。五。六。");
    stage.think(1_250, Thought::Ended { round });
    for result in [
        Ok(300),
        Err("坏了"),
        Err("坏了"),
        Ok(300),
        Err("坏了"),
        Ok(300),
    ] {
        stage.synth(1_300, result);
    }
    stage.advance(10_000);
    assert_eq!(
        stage.plays().iter().map(|p| p.1).collect::<Vec<_>>(),
        [1, 4, 6]
    );
    assert_eq!(unsaid(&stage), ["二。", "三。", "五。"]);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Muted { .. })), 0);
}

/// 第四节第 2 条第 6 项：连着失败 3 句：这一轮剩下的不合成，等这一轮结束；下一轮照常合成。
#[test]
fn three_failures_in_a_row_stop_the_round_from_synthesizing() {
    let mut stage = Stage::new(named_config());
    let round = begin(&mut stage);
    text(&mut stage, 1_200, round, "一。二。三。四。五");
    assert_eq!(synthesized(&stage).len(), 4);
    stage.synth(1_300, Err("坏了"));
    stage.synth(1_300, Err("坏了"));
    assert!(!stage.calls().contains(&Call::Forget(round)));
    stage.synth(1_300, Err("坏了"));
    assert_eq!(stage.calls().last(), Some(&Call::Forget(round)));
    text(&mut stage, 1_400, round, "。六。七");
    stage.think(1_500, Thought::Ended { round });
    assert_eq!(synthesized(&stage).len(), 4);
    assert_eq!(
        unsaid(&stage),
        ["一。", "二。", "三。", "四。", "五。", "六。", "七"]
    );
    assert_eq!(stage.logged(|e| matches!(e, Entry::Muted { .. })), 1);
    stage.advance(5_000);
    assert!(stage.plays().is_empty());
    assert_eq!(stage.heart.state(), voice_floor::State::Quiet);
    // 下一轮照常。
    stage.say(10_000, "小满，再说一次");
    let next = stage.round();
    assert_ne!(next, round);
    text(&mut stage, 11_200, next, "好的。");
    stage.think(11_300, Thought::Ended { round: next });
    assert_eq!(synthesized(&stage).len(), 5);
    stage.synth(11_400, Ok(500));
    stage.advance(15_000);
    assert_eq!(stage.plays().len(), 1);
}

/// 头脑先说用工具、工具回来、结束，句子后合成完：场控照流水线的先后收到，句子都播，没有一句被当成结束以后来的。
#[test]
fn sentences_synthesized_after_the_round_ended_still_play_in_order() {
    let mut stage = Stage::new(named_config());
    let round = begin(&mut stage);
    stage.think(1_150, Thought::Started { round });
    text(&mut stage, 1_200, round, "我查一下");
    stage.think(1_210, Thought::ToolStarted { round });
    stage.think(1_220, Thought::ToolReturned { round });
    text(&mut stage, 1_230, round, "查到了。明天下雨。");
    stage.think(1_240, Thought::Ended { round });
    assert_eq!(synthesized(&stage), ["我查一下", "查到了。", "明天下雨。"]);
    stage.synth_all(3_000, 400);
    stage.advance(10_000);
    assert_eq!(
        stage.plays().iter().map(|p| p.1).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!(unsaid(&stage).is_empty());
    assert_eq!(stage.heart.state(), voice_floor::State::Quiet);
}

/// 场控说没说出来的（AI 还在准备时人声超过 8 秒，准备好的句子过期）：头脑照轮收到这几句的原文。
#[test]
fn sentences_the_floor_drops_are_reported_unsaid() {
    let mut stage = Stage::new(named_config());
    let round = begin(&mut stage);
    stage.at(1_150, Msg::Onset { at: 1_150 });
    text(&mut stage, 1_200, round, "第一句。第二句。");
    stage.think(1_250, Thought::Ended { round });
    stage.synth_all(1_300, 500);
    stage.advance(10_000);
    assert!(stage.plays().is_empty());
    assert_eq!(unsaid(&stage), ["第一句。", "第二句。"]);
}
