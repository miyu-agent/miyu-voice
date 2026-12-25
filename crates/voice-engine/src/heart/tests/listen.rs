//! 听这一头：一次完整的来回；认字的先后乱了交出去的先后不乱；认不清楚；名字、主人、按键；一段人声怎么算完。

use voice_hear::{Confidence, Who};
use voice_turn::State;

use super::stage::{Call, KNOWN, Stage, named_config, plain};
use crate::{Control, EngineConfig, Entry, Line, Msg, Piece, Transcript, UNKNOWN};

fn lines(stage: &Stage) -> Vec<Line> {
    stage.pick(|call| match call {
        Call::Record(line) => Some(line),
        _ => None,
    })
}

fn last(stage: &Stage) -> Line {
    lines(stage).pop().expect("记过一行")
}

/// 交一个片段，认字的结果自己交。
fn piece(stage: &mut Stage, at: u64, speaker: Option<Who>, confidence: Confidence) -> u64 {
    let piece = Piece {
        start: at - 1_000,
        end: at,
        audio: vec![0.1; 16],
        speaker,
        confidence,
    };
    stage.at(at, Msg::Piece(piece));
    *stage.recognizing.last().expect("交去认了")
}

fn heard(stage: &mut Stage, at: u64, piece: u64, text: &str, clear: bool) {
    let text = text.to_string();
    let result = Ok(Transcript { text, clear });
    stage.at(at, Msg::Transcribed { piece, result });
}

#[test]
fn one_full_exchange_calls_everything_in_order() {
    let mut stage = Stage::new();
    stage.replies(&["今天晴天。适合出门！"]);
    let id = stage.say(0, "小满，今天天气怎么样？");
    stage.advance(10_000);
    let line = Line {
        speaker: "阿青".to_string(),
        start: 0,
        end: 1_000,
        text: "小满，今天天气怎么样？".to_string(),
        owner: true,
        named: true,
        pressed: false,
        confidence: Confidence::Sure,
    };
    let expected = [
        (1_600, Call::Recognize(1)),
        (1_900, Call::Record(line)),
        (
            1_900,
            Call::Open {
                round: 1,
                items: vec![id],
                owner: true,
                names: vec![],
                unheard: vec![],
            },
        ),
        (2_900, Call::Synthesize("今天晴天。".to_string())),
        (2_950, Call::Synthesize("适合出门！".to_string())),
        (3_000, Call::Play("今天晴天。".to_string())),
        (4_000, Call::Play("适合出门！".to_string())),
        (5_000, Call::Settle(id, voice_turn::Outcome::Answered)),
    ];
    assert_eq!(stage.timed(), expected);
    assert_eq!(stage.heart.state(), State::Listen);
    assert_eq!(stage.heart.deadline(), None);
}

#[test]
fn transcripts_that_come_back_out_of_order_are_told_in_piece_order() {
    let mut stage = Stage::new();
    stage.auto_ear = false;
    let ids =
        [1_000, 2_000, 3_000].map(|at| piece(&mut stage, at, Some(Who::Auto(1)), Confidence::Sure));
    heard(&mut stage, 3_100, ids[2], "第三段", true);
    heard(&mut stage, 3_200, ids[1], "第二段", true);
    assert!(lines(&stage).is_empty(), "第一段还没认完");
    heard(&mut stage, 3_300, ids[0], "第一段", true);
    let texts = |stage: &Stage| -> Vec<String> {
        let lines = lines(stage).into_iter();
        lines.map(|line| line.text).collect()
    };
    assert_eq!(texts(&stage), ["第一段", "第二段", "第三段"]);
    heard(&mut stage, 3_400, ids[1], "又一次", true);
    assert_eq!(texts(&stage).len(), 3, "认过的不再认");
}

/// 认不清楚、没有字、认不了：不记台本、不开轮，也不会一直等着。
#[test]
fn an_unclear_transcript_is_not_recorded_and_starts_nothing() {
    let mut stage = Stage::new();
    stage.auto_ear = false;
    stage.voice(0, 1_000, &[("阿青", ""), ("阿青", ""), ("阿青", "")]);
    stage.advance(1_600);
    heard(&mut stage, 1_700, 1, "小满，你好", false);
    heard(&mut stage, 1_710, 2, "  ", true);
    let result = Err("坏了".to_string());
    stage.at(1_720, Msg::Transcribed { piece: 3, result });
    assert_eq!(stage.logged(|e| matches!(e, Entry::Unclear { .. })), 2);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Unheard { .. })), 1);
    let chat = stage.chat(1_800);
    assert_eq!(stage.opened(), [(1, vec![chat])], "马上就能开");
    assert!(lines(&stage).is_empty());
}

/// 名字按读音比：识别写成了别的字也认得。
#[test]
fn the_name_is_matched_by_sound() {
    let named = |names: &[&str], text: &str| {
        let config = EngineConfig {
            names: names.iter().map(ToString::to_string).collect(),
            ..EngineConfig::default()
        };
        let mut stage = Stage::with(config, plain());
        stage.say(0, text);
        last(&stage).named
    };
    assert!(named(&["小满"], "小满你说呢"));
    assert!(named(&["小满"], "晓曼你说呢"));
    assert!(!named(&["小满"], "你说呢"));
    assert!(!named(&[], "小满你说呢"));
}

#[test]
fn speakers_are_written_by_name_number_or_the_unknown_mark() {
    let mut stage = Stage::new();
    stage.auto_ear = false;
    let who = [
        (Some(Who::Named("阿青".to_string())), Confidence::Sure),
        (Some(Who::Auto(3)), Confidence::Likely),
        (None, Confidence::Unsure),
    ];
    for ((speaker, confidence), at) in who.into_iter().zip([1_000, 3_000, 5_000]) {
        let id = piece(&mut stage, at, speaker, confidence);
        heard(&mut stage, at + 100, id, "随便说说", true);
    }
    let written: Vec<(String, Confidence)> = lines(&stage)
        .into_iter()
        .map(|line| (line.speaker, line.confidence))
        .collect();
    let expected = [
        ("阿青".to_string(), Confidence::Sure),
        ("#3".to_string(), Confidence::Likely),
        (UNKNOWN.to_string(), Confidence::Unsure),
    ];
    assert_eq!(written, expected);
}

/// 名单里的人、把握确定才是主人；没有名单的（主人私聊）谁说的都是。
#[test]
fn only_a_sure_voice_on_the_list_is_an_owner() {
    let owner = |owners: Option<&[&str]>, confidence: Confidence| {
        let mut stage = Stage::new();
        stage.auto_ear = false;
        stage.owners(owners);
        let who = Some(Who::Named("阿青".to_string()));
        let id = piece(&mut stage, 1_000, who, confidence);
        heard(&mut stage, 1_100, id, "随便说说", true);
        last(&stage).owner
    };
    assert!(owner(Some(&["阿青"]), Confidence::Sure));
    assert!(!owner(Some(&["阿青"]), Confidence::Likely));
    assert!(!owner(Some(&["主人甲"]), Confidence::Sure));
    assert!(!owner(Some(&[]), Confidence::Sure));
    assert!(owner(None, Confidence::Unsure));
}

/// 按了「对它说」以后说的第一句记着，第二句不记；按以前就说完了的那一句不算；关掉了也不算。
#[test]
fn only_the_first_line_after_the_talk_key_is_marked() {
    let mut stage = Stage::new();
    stage.press(0, Control::Talk(true));
    stage.say(500, "第一句");
    assert!(last(&stage).pressed);
    stage.say(5_000, "第二句");
    assert!(!last(&stage).pressed);

    stage.voice(10_000, 1_000, &[("阿青", "按以前的")]);
    stage.press(11_700, Control::Talk(true));
    stage.advance(10_000 + KNOWN);
    assert!(!last(&stage).pressed);
    stage.press(13_000, Control::Talk(false));
    stage.say(14_000, "关了以后");
    assert!(!last(&stage).pressed);
}

/// 一段人声切出几句：都认完了才开轮，一起交给它。
#[test]
fn a_voice_cut_into_pieces_is_done_when_the_last_one_is() {
    let mut stage = Stage::new();
    stage.auto_ear = false;
    stage.voice(0, 4_000, &[("阿青", ""), ("小林", "")]);
    stage.advance(4_600);
    heard(&mut stage, 4_700, 1, "你先说", true);
    assert!(stage.opened().is_empty());
    heard(&mut stage, 4_800, 2, "好，我先说", true);
    assert_eq!(stage.opened(), [(1, vec![1, 2])]);
}

/// 停一下又接着说：不会在当中开轮；静够 0.6 秒的才认，认完才开。
#[test]
fn a_short_pause_inside_a_sentence_does_not_open_a_round() {
    let mut stage = Stage::new();
    stage.at(300, Msg::Onset { at: 0 });
    let chat = stage.chat(400);
    stage.at(1_100, Msg::Pause { at: 1_000 });
    stage.at(1_500, Msg::Resume { at: 1_450 });
    stage.at(2_100, Msg::Pause { at: 2_000 });
    stage.advance(2_600);
    assert!(stage.opened().is_empty());
    stage.at(2_600, Msg::Quiet { at: 2_000 });
    assert_eq!(stage.opened(), [(1, vec![chat])], "一个片段都没有的");
}

/// 上一个区间没有报结束又开口：不会一直算有人在说话。
#[test]
fn a_lost_end_does_not_leave_a_voice_open() {
    let mut stage = Stage::new();
    stage.at(300, Msg::Onset { at: 0 });
    stage.say(5_000, "小满，在吗");
    assert_eq!(stage.opened().len(), 1);
}

/// 人声最长连续多久：变长了才记。
#[test]
fn the_longest_unbroken_voice_is_logged_when_it_grows() {
    let mut stage = Stage::new();
    for (at, ms) in [(0, 2_000), (10_000, 1_000), (20_000, 5_000)] {
        stage.voice(at, ms, &[("阿青", "")]);
        stage.advance(at + 9_000);
    }
    let longest = stage.entries().into_iter().filter_map(|e| match e {
        Entry::Longest { ms } => Some(ms),
        _ => None,
    });
    assert_eq!(longest.collect::<Vec<u64>>(), [2_000, 5_000]);
}

#[test]
fn a_time_earlier_than_the_last_one_counts_as_the_last_one() {
    let mut stage = Stage::with(named_config(), plain());
    stage.chat(5_000);
    stage.heart.step(1_000, Msg::Tick);
    assert_eq!(stage.heart.state(), State::Think);
}
