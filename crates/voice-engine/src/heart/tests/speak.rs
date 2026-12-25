//! 说这一头：切句；有人出声就停、没有字从头再念；念到了哪里、哪几句没念；作废以后晚到的结果不出声；合成、放音出岔子不会卡住。

use voice_turn::{Outcome, State};

use super::stage::{Call, Stage, named_config};
use crate::{Entry, RoundState, Spoken, Stale, Thought};

/// 阿青叫了小满，小满回 `reply`，每句 2 秒，头一句从 3 秒起念。
fn answering(reply: &str) -> (Stage, u64, u64) {
    let mut stage = Stage::new();
    stage.clip_ms = 2_000;
    stage.replies(&[reply]);
    let id = stage.say(0, "小满，说点什么");
    let round = stage.round();
    (stage, round, id)
}

/// 同上，合成的结果自己交；四句都交去合成了，在 2 秒。
fn synthesizing(reply: &str) -> (Stage, u64, u64) {
    let mut stage = Stage::new();
    stage.auto_synth = false;
    let id = stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.text(2_000, round, reply);
    stage.end(2_000, round);
    (stage, round, id)
}

#[test]
fn one_character_at_a_time_or_all_at_once_gives_the_same_sentences() {
    let whole =
        "先看代码：\n```\nlet a = 1。\n```\n| 甲 | 乙 |\n| 一。 | 二 |\n好的。Then go. 最后";
    let run = |size: usize| {
        let mut stage = Stage::new();
        stage.say(0, "小满，说点什么");
        let round = stage.round();
        let chars: Vec<char> = whole.chars().collect();
        for (piece, at) in chars.chunks(size).zip(2_000..) {
            stage.text(at, round, &piece.iter().collect::<String>());
        }
        stage.end(2_500, round);
        stage.synthesized()
    };
    let at_once = run(usize::MAX);
    let expected = [
        "先看代码：",
        "| 甲 | 乙 |\n| 一。 | 二 |\n好的。",
        "Then go.",
        "最后",
    ];
    assert_eq!(at_once, expected);
    assert_eq!(run(1), at_once);
}

#[test]
fn a_sentence_with_nothing_to_say_is_not_synthesized() {
    let links = |text: &str| (!text.contains("http")).then(|| text.to_string());
    let mut stage = Stage::with(named_config(), Box::new(links));
    stage.replies(&["看这个。http://example.com/a。好的。"]);
    stage.say(0, "小满，说点什么");
    stage.advance(10_000);
    assert_eq!(stage.plays().len(), stage.synthesized().len());
    assert!(!stage.plays().concat().contains("http"));
    assert_eq!(stage.logged(|e| matches!(e, Entry::Unspeakable { .. })), 1);
}

/// 念着的时候有人出声：当场停。说了话的，告诉它念到了哪里、哪几句没念，在为那句话开轮以前；旧的不再念。
#[test]
fn the_reach_and_the_rest_are_told_before_the_next_round() {
    let (mut stage, round, first) = answering("先选甲这个盘。再点一下安装按钮。最后重启一次。");
    // 第二句从 5 秒念到 7 秒；5.7 秒开口，6 秒报开口。
    let second = stage.say(5_700, "不对，是乙不是甲");
    let at = |wanted: Call| {
        let calls = stage.timed();
        let found = calls.iter().position(|(_, call)| *call == wanted);
        found.map(|index| (calls[index].0, index))
    };
    let stopped = at(Call::Stop).expect("停了");
    assert_eq!(stopped.0, 6_000);
    let heard = stage.heard();
    assert_eq!(
        heard,
        [(vec!["先选甲这个盘。".to_string()], "再点一下".to_string())]
    );
    assert_eq!(stage.unsaid(), ["最后重启一次。"]);
    let cut = |(_, call): &(u64, Call)| matches!(call, Call::Cut { .. });
    let cut = stage.timed().iter().position(cut).expect("告诉过");
    let open = Call::Open {
        round: round + 1,
        items: vec![second],
        owner: true,
        names: vec![],
        unheard: vec![],
    };
    assert!(at(open).expect("开了下一轮").1 > cut);
    stage.advance(30_000);
    assert_eq!(stage.plays().len(), 2, "旧的不再念");
    assert_eq!(stage.settled()[0], (first, Outcome::Answered));
    let states = [RoundState::Started, RoundState::Interrupted];
    assert_eq!(stage.states(round), states);
}

/// 没有字的一声：那一句从头再念，往下照念，不重新合成，什么都不告诉头脑。被停的那一次播放晚到的报告不当成重播的那一次。
#[test]
fn a_voice_without_words_replays_the_sentence_from_the_start() {
    let (mut stage, round, _) = answering("先选甲这个盘。再点一下安装按钮。");
    stage.voice(3_200, 400, &[("阿青", "")]);
    stage.advance(30_000);
    let expected = ["先选甲这个盘。", "先选甲这个盘。", "再点一下安装按钮。"];
    assert_eq!(stage.plays(), expected);
    assert_eq!(stage.synthesized().len(), 2);
    assert_eq!(stage.logged(|e| *e == Entry::Held { round, id: 1 }), 1);
    let late = Entry::Stale { what: Stale::Mouth };
    assert_eq!(stage.logged(|e| *e == late), 1);
    let finished = |e: &Entry| matches!(e, Entry::Said { finished: true, .. });
    assert_eq!(stage.logged(finished), 2);
    assert!(stage.heard().is_empty() && stage.unsaid().is_empty());
}

/// 剩不到 0.5 秒的让它念完，后面的不念。
#[test]
fn a_sentence_that_is_nearly_done_is_let_finish() {
    let (mut stage, _, _) = answering("先选甲这个盘。再点一下安装按钮。");
    // 头一句 5 秒念完，4.7 秒报开口。
    stage.say(4_400, "我插一句话");
    assert!(!stage.calls().contains(&Call::Stop));
    let finished = |e: &Entry| matches!(e, Entry::Said { finished: true, .. });
    assert_eq!(stage.logged(finished), 1);
    assert_eq!(stage.unsaid(), ["再点一下安装按钮。"]);
}

/// 说到一半没说完的都告诉头脑：停在半句上的带后半截，让它停的写明；快念完的那一句会念完，算听到了；两句之间断的没有后半截。
#[test]
fn how_a_reply_broke_off_is_told_once() {
    let told = |stage: &Stage| {
        let told = stage.calls().into_iter().filter_map(|call| match call {
            Call::Cut { heard, .. } => heard,
            _ => None,
        });
        told.collect::<Vec<_>>()
    };
    let heard = |done: &[&str], cut: Option<&str>, rest: &str, stopped| crate::Heard {
        done: done.iter().map(ToString::to_string).collect(),
        cut: cut.map(ToString::to_string),
        rest: rest.to_string(),
        stopped,
    };
    let two = "先选甲这个盘。再点一下安装按钮。";
    let (mut stage, ..) = answering(two);
    stage.say(5_700, "不对，是乙不是甲");
    let cut = heard(&["先选甲这个盘。"], Some("再点一下"), "安装按钮。", false);
    assert_eq!(told(&stage), [cut]);
    let (mut stage, ..) = answering(two);
    stage.at(6_000, crate::Msg::Control(crate::Control::Stop));
    let cut = heard(&["先选甲这个盘。"], Some("再点一下"), "安装按钮。", true);
    assert_eq!(told(&stage), [cut]);
    let (mut stage, ..) = answering(two);
    stage.say(4_400, "我插一句话");
    assert_eq!(told(&stage), [heard(&["先选甲这个盘。"], None, "", false)]);
    // 很短的一声，认出来的时候头一句还剩 0.2 秒。
    let (mut stage, ..) = answering(two);
    stage.voice(3_700, 200, &[("阿青", "等等")]);
    stage.advance(4_800);
    assert_eq!(told(&stage), [heard(&["先选甲这个盘。"], None, "", false)]);
    // 头一句念完了，后面的还没写出来。
    let mut stage = Stage::new();
    stage.clip_ms = 2_000;
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.text(2_000, round, "先选甲这个盘。再点");
    stage.say(9_000, "我插一句话");
    assert_eq!(told(&stage), [heard(&["先选甲这个盘。"], None, "", false)]);
}

#[test]
fn after_an_interrupt_late_results_make_no_sound() {
    let (mut stage, round, _) = synthesizing("第一句。第二句。");
    stage.say(2_100, "等一下");
    let next = stage.round();
    assert_ne!(next, round);
    assert!(stage.calls().contains(&Call::Interrupt(round)));
    assert!(stage.calls().contains(&Call::Forget(round)));
    assert_eq!(stage.unsaid(), ["第一句。", "第二句。"]);
    stage
        .synthesizing
        .push_back((round, 1, "第一句。".to_string()));
    stage.synth(4_100, Ok(1_000));
    stage.text(4_200, round, "第三句。");
    stage.end(4_300, round);
    let id = 99;
    stage.at(4_400, crate::Msg::Mouth(Spoken::Ended { id }));
    stage.advance(8_000);
    assert!(stage.plays().is_empty());
    assert_eq!(stage.synthesized().len(), 2);
    let late = |what: Stale| stage.logged(|e| *e == Entry::Stale { what });
    assert_eq!(late(Stale::Synthesized), 1);
    assert_eq!(late(Stale::Mouth), 1);
    assert!(late(Stale::Brain) >= 2);
    assert_eq!(stage.heart.state(), State::Think);
}

#[test]
fn a_failed_synthesis_is_skipped_and_a_success_resets_the_count() {
    let (mut stage, round, id) = synthesizing("一。二。三。四。五。六。");
    for result in [
        Err("坏了"),
        Err("坏了"),
        Ok(1_000),
        Err("坏了"),
        Err("坏了"),
        Ok(1_000),
    ] {
        stage.synth(2_100, result);
    }
    stage.advance(20_000);
    assert_eq!(stage.plays(), ["三。", "六。"]);
    assert_eq!(stage.unspeakable(), ["一。", "二。", "四。", "五。"]);
    assert_eq!(stage.logged(|e| *e == Entry::Muted { round }), 0);
    assert_eq!(stage.settled(), [(id, Outcome::Answered)]);
}

/// 连着三句合成不了：这一轮剩下的不合成。念过一句的，照常结束。
#[test]
fn three_failures_in_a_row_stop_the_round_from_synthesizing() {
    let (mut stage, round, id) = synthesizing("一。二。三。四。五。");
    stage.synth(2_100, Ok(1_000));
    for _ in 0..3 {
        stage.synth(2_200, Err("坏了"));
    }
    assert_eq!(stage.logged(|e| *e == Entry::Muted { round }), 1);
    assert!(stage.calls().contains(&Call::Forget(round)));
    stage.advance(20_000);
    assert_eq!(stage.plays(), ["一。"]);
    assert_eq!(stage.unspeakable(), ["二。", "三。", "四。", "五。"]);
    assert_eq!(stage.settled(), [(id, Outcome::Answered)]);
}

/// 一句都没合成出来：照出错报，2 秒后再来一次，再不行算回过了。
#[test]
fn a_round_that_never_got_a_sound_counts_as_failed() {
    let mut stage = Stage::new();
    stage.replies(&["✗一。✗二。", "✗三。"]);
    let id = stage.say(0, "小满，说点什么");
    stage.advance(30_000);
    assert_eq!(stage.opened(), [(1, vec![id]), (2, vec![id])]);
    assert_eq!(stage.settled(), [(id, Outcome::Answered)]);
    let states = [RoundState::Started, RoundState::Interrupted];
    assert_eq!(stage.states(1), states);
}

/// 头脑先说结束、句子后合成完：结束排在句子后面，照先后念。
#[test]
fn the_end_waits_for_the_sentences_before_it() {
    let (mut stage, round, _) = synthesizing("一。二。");
    stage.advance(4_000);
    assert_eq!(stage.states(round), [RoundState::Started]);
    stage.synth(4_000, Ok(1_000));
    stage.synth(4_100, Ok(1_000));
    stage.advance(20_000);
    assert_eq!(stage.plays(), ["一。", "二。"]);
    let states = [RoundState::Started, RoundState::Ended];
    assert_eq!(stage.states(round), states);
}

/// 嘴一直不报念完：时长过了再等 5 秒，当念完，往下念。连开始都不报的也一样。
#[test]
fn a_mouth_that_never_reports_the_end_is_given_up_on() {
    for started in [false, true] {
        let (mut stage, _, id) = answering("一。二。");
        stage.auto_mouth = false;
        stage.advance(3_000);
        if started {
            stage.at(3_500, crate::Msg::Mouth(Spoken::Started { id: 1 }));
        }
        let due = if started { 10_500 } else { 10_000 };
        stage.advance(due - 1);
        assert_eq!(stage.plays().len(), 1);
        stage.advance(due);
        assert_eq!(stage.plays().len(), 2);
        assert_eq!(stage.logged(|e| matches!(e, Entry::PlayFailed { .. })), 1);
        stage.advance(60_000);
        assert_eq!(stage.settled(), [(id, Outcome::Answered)]);
        assert_eq!(stage.heart.state(), State::Listen);
    }
}

/// 放不出来的当念完：往下念，告诉头脑没念。
#[test]
fn a_sentence_the_mouth_cannot_play_does_not_stop_the_rest() {
    let (mut stage, _, _) = answering("一。二。");
    stage.auto_mouth = false;
    stage.advance(3_000);
    let error = "没有音箱".to_string();
    stage.at(3_100, crate::Msg::Mouth(Spoken::Failed { id: 1, error }));
    assert_eq!(stage.plays(), ["一。", "二。"]);
    stage.at(5_000, crate::Msg::Mouth(Spoken::Ended { id: 2 }));
    assert_eq!(stage.unspeakable(), ["一。"]);
    assert_eq!(stage.heart.state(), State::Listen);
}

/// 用工具的时候有人说话：并进去，听到以前写的不再念；没并进去的下一轮回。
#[test]
fn words_while_it_works_are_joined_and_older_sentences_are_dropped() {
    for joined in [true, false] {
        let mut stage = Stage::new();
        stage.auto_synth = false;
        stage.say(0, "小满，查一下");
        let round = stage.round();
        stage.text(2_000, round, "我去查。");
        stage.think(2_010, Thought::Working { round });
        let id = stage.say(2_100, "还有明天的");
        assert!(stage.calls().contains(&Call::Join(round, id)));
        assert!(!stage.calls().contains(&Call::Interrupt(round)));
        stage.think(4_100, Thought::Joined { round, id, joined });
        stage.end(4_200, round);
        stage.advance(5_000);
        assert_eq!(stage.unsaid(), ["我去查。"]);
        assert!(stage.plays().is_empty());
        assert_eq!(stage.opened().len(), if joined { 1 } else { 2 });
    }
}
