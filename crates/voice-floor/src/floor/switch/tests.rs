//! 施工 LV-11 第二节甲：换了会话的六条规则。

mod plain_after;
mod quiet;

use crate::floor::stage::{Stage, judged, paid, sentence, to_ai, written};
use crate::{Action, Event, Kind, Previous, Reached, Reason, To, What, Why};

/// AI 在回甲的话：三句各 2 秒排着。交回舞台和第一句开播的时间（同 `voice/tests.rs`）。
fn speaking(seed: u64) -> (Stage, u64) {
    let mut stage = Stage::new(seed).player();
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, to_ai("l1", 1_000));
    stage.at(1_150, sentence(1, 1, 2_000));
    stage.at(1_160, sentence(1, 2, 2_000));
    stage.at(1_170, sentence(1, 3, 2_000));
    stage.until(1_700);
    let first = stage.plays()[0].0;
    (stage, first)
}

/// `from` 以后交出的、不是记一笔的动作。
fn acted_since(stage: &Stage, from: u64) -> Vec<Action> {
    stage
        .actions
        .iter()
        .filter(|(at, action)| *at >= from && !matches!(action, Action::Log(_)))
        .map(|(_, action)| action.clone())
        .collect()
}

/// `from` 以后记的每一笔的原因。
fn whys_since(stage: &Stage, from: u64) -> Vec<Why> {
    stage
        .notes()
        .into_iter()
        .filter(|(at, _)| *at >= from)
        .map(|(_, note)| note.why)
        .collect()
}

/// 第 1 条：正在播的立刻停、这一轮打断（带听到了哪里）、排着的丢掉；记的原因是 `Switch`，不是「让它停」。
#[test]
fn a_switch_stops_and_interrupts_like_hush_but_says_switch() {
    let (mut stage, first) = speaking(1);
    let at = first + 500;
    stage.at(
        at,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    assert_eq!(
        acted_since(&stage, at),
        [
            Action::Stop,
            Action::Interrupt {
                round: 1,
                reached: Reached {
                    done: Vec::new(),
                    cut: Some((1, 500)),
                },
            },
        ]
    );
    let whys = whys_since(&stage, at);
    assert!(whys.contains(&Why::Switch), "{whys:?}");
    assert!(!whys.contains(&Why::Hush), "{whys:?}");
    stage.until(at + 20_000);
    assert_eq!(stage.plays().len(), 1);
}

/// 第 2 条：切换不设那 30 秒，切换以前「让它停」设的也清掉：普通文字照「普通文字」的规则开始（离 AI 停下 4 秒）。
/// 只「让它停」、不切换的对照要等到 30 秒。
#[test]
fn a_switch_has_no_quiet_period_and_lifts_an_earlier_one() {
    let run = |switch: bool| {
        let (mut stage, first) = speaking(2);
        let hush = first + 500;
        stage.at(hush, Event::Hush);
        if switch {
            stage.at(
                hush + 1_000,
                Event::Switch {
                    plain_after: None,
                    speak_max: None,
                },
            );
        }
        stage.post(hush + 2_000, written("p1", Kind::Plain));
        stage.until(hush + 40_000);
        let starts = stage.starts();
        (
            starts.len(),
            starts.last().map(|(at, start)| (*at - hush, start.reason)),
        )
    };
    assert_eq!(run(true), (2, Some((4_000, Reason::Plain))));
    assert_eq!(run(false), (2, Some((30_000, Reason::Plain))));
}

/// 第 3 条：等着回的文字（付费、点名、普通）、不确定的语音都忘掉；只剩「安静了很久」从切换的时刻数满 40 秒，
/// 当前情况里上一轮是「还没有过」、不在聊得正热、安静的时长不早于切换（第 4 条和协调方补的那一条）。
#[test]
fn a_switch_forgets_what_was_waiting_and_counts_silence_from_itself() {
    let (mut stage, first) = speaking(3);
    stage.post(first + 100, paid("g1", &["阿青"]));
    stage.post(first + 200, written("n1", Kind::Named));
    stage.post(first + 300, written("p1", Kind::Plain));
    let at = first + 500;
    stage.at(
        at,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    let held = stage.floor.held();
    assert_eq!(
        (held.paid, held.texts, held.owed, held.addressed),
        (0, 0, 0, 0)
    );
    stage.until(at + 100_000);
    let starts: Vec<_> = stage.starts().into_iter().skip(1).collect();
    assert_eq!(starts.len(), 1, "{starts:?}");
    let (when, start) = &starts[0];
    assert_eq!((*when, start.reason), (at + 40_000, Reason::Silence));
    assert!(start.lines.is_empty());
    assert_eq!(start.situation.previous, Previous::Nothing);
    assert!(!start.situation.hot);
    assert_eq!(start.situation.since_ai, Some(40_000));
    assert_eq!(start.situation.since_voice, Some(40_000));
}

/// 第 3 条：被切换打断的付费那一轮不补致谢；「它选择不说」翻的倍、上一轮结束的时间也忘掉。
#[test]
fn owed_thanks_and_cooldowns_are_forgotten() {
    let mut stage = Stage::new(4).player();
    stage.post(1_000, paid("g1", &["阿青"]));
    stage.at(1_100, sentence(1, 1, 3_000));
    stage.at(1_200, Event::RoundEnded { round: 1 });
    stage.at(
        2_000,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    stage.until(10_000);
    assert_eq!(stage.starts().len(), 1);
    assert!(
        !stage
            .notes()
            .iter()
            .any(|(_, note)| matches!(note.what, What::Owe(_)))
    );
    // 普通文字的一轮一句不出：原来翻倍（不切换时下一条要等 8 秒，第 9100 毫秒）；施工 LV-36 起普通的文字不翻倍，切换不切换
    // 下一条都是来了就开始（AI 还没出过声，不用等）。
    let run = |switch: bool| {
        let mut stage = Stage::new(5).player();
        stage.post(1_000, written("p1", Kind::Plain));
        stage.at(1_100, Event::RoundEnded { round: 1 });
        assert!(
            !stage
                .notes()
                .iter()
                .any(|(_, note)| matches!(note.what, What::Double(..)))
        );
        if switch {
            stage.at(
                2_000,
                Event::Switch {
                    plain_after: None,
                    speak_max: None,
                },
            );
        }
        stage.post(3_000, written("p2", Kind::Plain));
        stage.until(30_000);
        stage.starts().get(1).map(|(at, _)| *at)
    };
    assert_eq!(run(false), Some(3_000));
    assert_eq!(run(true), Some(3_000));
}

/// 第 5 条：切换时有人正在说话：压低的音量不在切换时恢复，人声结束才恢复；这一句照常判断、算新会话里的话，开始的一轮
/// 回它，第一句离人声结束 200 到 600 毫秒。施工 LV-62：原来在第 1 句播了 300 毫秒时开口；开口就停以后那样不压低，所以改成
/// 第 1 句还剩 400 毫秒时开口（照旧压低、让它播完）。
#[test]
fn a_voice_going_on_at_the_switch_is_heard_out() {
    let (mut stage, first) = speaking(6);
    let onset = first + 1_600;
    stage.at(onset, Event::Onset { at: onset });
    let at = onset + 200;
    stage.at(
        at,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    assert!(!acted_since(&stage, at).contains(&Action::Unduck));
    stage.at(onset + 2_000, Event::Quiet { at: onset + 2_000 });
    assert_eq!(acted_since(&stage, at + 1), [Action::Unduck]);
    stage.at(onset + 2_100, to_ai("l9", onset + 2_000));
    stage.at(onset + 2_150, sentence(2, 10, 1_000));
    stage.until(onset + 5_000);
    let starts = stage.starts();
    assert_eq!(starts.len(), 2);
    assert_eq!(
        (starts[1].1.reason, starts[1].1.lines.clone()),
        (Reason::Addressed, vec!["l9".to_string()])
    );
    let plays = stage.plays();
    let (played, id) = plays[plays.len() - 1];
    assert_eq!(id, 10);
    assert!(
        (onset + 2_200..=onset + 2_600).contains(&played),
        "{played}"
    );
}

/// 第 6 条：切换以后才到的、属于旧的一轮的事件（开始、句子、工具、结束、开始播、播完、被停）不交任何动作，每件记一笔
/// （原因 `Switch`），不算不合常理。对照：只「让它停」时迟到的句子交「没说出来」、记成不合常理。
#[test]
fn late_events_of_the_old_round_do_nothing_but_leave_a_note() {
    let late = [
        sentence(1, 9, 1_000),
        Event::RoundStarted { round: 1 },
        Event::ToolStarted { round: 1 },
        Event::ToolReturned { round: 1 },
        Event::RoundEnded { round: 1 },
        Event::PlayStarted { id: 2 },
        Event::PlayEnded { id: 2 },
        Event::PlayStopped { id: 3, played: 0 },
        Event::PlayEnded { id: 1 },
    ];
    let (mut stage, first) = speaking(7);
    let at = first + 500;
    stage.at(
        at,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    let after = at + 100;
    for (index, event) in late.iter().enumerate() {
        stage.at(after + u64::try_from(index).unwrap(), event.clone());
    }
    assert_eq!(acted_since(&stage, after), []);
    let whys = whys_since(&stage, after);
    assert_eq!(whys, vec![Why::Switch; late.len()]);
    let (mut hushed, first) = speaking(7);
    hushed.at(first + 500, Event::Hush);
    hushed.at(first + 600, sentence(1, 9, 1_000));
    assert_eq!(
        acted_since(&hushed, first + 600),
        [Action::Unsaid { ids: vec![9] }]
    );
    assert!(matches!(
        whys_since(&hushed, first + 600)[..],
        [Why::Odd(_)]
    ));
}

/// 切换以后新的轮照常：新会话里没回过的文字开始的一轮不受影响，`judged` 的「不确定」也照常留着等。
#[test]
fn new_rounds_after_a_switch_work_as_usual() {
    let mut stage = Stage::new(8).player();
    stage.at(
        500,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    stage.at(1_000, Event::Onset { at: 1_000 });
    stage.at(2_000, Event::Quiet { at: 2_000 });
    stage.at(2_100, judged("u1", To::Unsure, 2_000));
    stage.until(10_000);
    let starts = stage.starts();
    assert_eq!(starts.len(), 1);
    assert_eq!((starts[0].0, starts[0].1.reason), (4_000, Reason::Unsure));
    assert!(
        stage
            .notes()
            .iter()
            .any(|(at, note)| *at == 500 && note.why == Why::Switch)
    );
}

/// 第 3 条：不确定的语音两次之间的冷却（上一次开始的时间、翻的倍）忘掉：切换以后新的一句照「刚起来」2 秒后就开始。
#[test]
fn the_unsure_cooldown_is_forgotten() {
    let run = |switch: bool| {
        let mut stage = Stage::new(9).player();
        stage.at(0, Event::Onset { at: 0 });
        stage.at(1_000, Event::Quiet { at: 1_000 });
        stage.at(1_100, judged("u1", To::Unsure, 1_000));
        stage.until(3_000);
        stage.at(3_100, Event::RoundEnded { round: 1 });
        if switch {
            stage.at(
                4_000,
                Event::Switch {
                    plain_after: None,
                    speak_max: None,
                },
            );
        }
        stage.at(5_000, Event::Onset { at: 5_000 });
        stage.at(6_000, Event::Quiet { at: 6_000 });
        stage.at(6_100, judged("u2", To::Unsure, 6_000));
        stage.until(12_000);
        stage
            .starts()
            .iter()
            .map(|(at, _)| *at)
            .collect::<Vec<u64>>()
    };
    assert_eq!(run(false), [3_000]);
    assert_eq!(run(true), [3_000, 8_000]);
}

/// 第 1 条：被人声打断、剩下不到 500 毫秒让它播完的那一句，切换时也立刻停（同「让它停」）。施工 LV-62：原来在第 1 句播了
/// 800 毫秒时开口、攒够 800 毫秒时剩 400 毫秒让它播完；现在开口就停，要「让它播完」得是被短的一声停过、重播时只压低的那一句
/// （丙）：第 1 句播了 300 毫秒时短的一声，重播；重播了 800 毫秒时再开口，攒够 800 毫秒时剩 400 毫秒。
#[test]
fn a_sentence_let_finish_is_stopped_by_a_switch() {
    let (mut stage, first) = speaking(10);
    stage.at(first + 300, Event::Onset { at: first + 300 });
    stage.at(first + 500, Event::Quiet { at: first + 500 });
    stage.until(first + 800);
    let first = first + 800;
    assert_eq!(stage.plays().last(), Some(&(first, 1)), "重播");
    let onset = first + 800;
    stage.at(onset, Event::Onset { at: onset });
    stage.until(first + 1_650);
    assert!(stage.noted(What::LetFinish(1)));
    assert_eq!(stage.find(|action| *action == Action::Stop).len(), 0);
    stage.at(
        first + 1_700,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    // 施工 LV-47：被人声打断的那一轮留着，切换时作废（交打断，完整播完的一句都没有）。
    assert_eq!(
        acted_since(&stage, first + 1_700),
        [
            Action::Interrupt {
                round: 1,
                reached: crate::Reached {
                    done: Vec::new(),
                    cut: None
                }
            },
            Action::Stop
        ]
    );
}

/// 原来第 3 条的「普通文字翻的倍忘掉」：AI 上一次说话以后，普通文字那一轮一句不出，下一条要离那一轮结束 8 秒（第 14100
/// 毫秒），切换以后照原值。施工 LV-36 起普通的文字不翻倍：切换不切换，下一条都只等离 AI 说完 4 秒（已经过了，来了就开始）。
#[test]
fn a_plain_text_after_a_silent_plain_round_waits_only_for_the_ai_end() {
    let run = |switch: bool| {
        let mut stage = Stage::new(11).player();
        stage.post(1_000, written("n1", Kind::Named));
        stage.at(1_000, sentence(1, 1, 1_000));
        stage.at(1_010, Event::RoundEnded { round: 1 });
        stage.until(2_100);
        stage.post(2_100, written("p1", Kind::Plain));
        stage.until(6_000);
        stage.at(6_100, Event::RoundEnded { round: 2 });
        assert!(
            !stage
                .notes()
                .iter()
                .any(|(_, note)| matches!(note.what, What::Double(..)))
        );
        if switch {
            stage.at(
                6_500,
                Event::Switch {
                    plain_after: None,
                    speak_max: None,
                },
            );
        }
        stage.post(7_000, written("p2", Kind::Plain));
        stage.until(20_000);
        stage
            .starts()
            .iter()
            .map(|(at, start)| (*at, start.reason))
            .collect::<Vec<_>>()
    };
    let without = run(false);
    let with = run(true);
    assert_eq!(without[..2], with[..2]);
    assert_eq!(without[2], (7_000, Reason::Plain));
    assert_eq!(with[2], (7_000, Reason::Plain));
}

/// 第 4 条和协调方补的一条：切换时什么都没在播，「安静了很久」也从切换的时刻数；当前情况里离 AI 说完的时长不早于切换。
#[test]
fn silence_counts_from_the_switch_even_when_nothing_was_playing() {
    let mut stage = Stage::new(12).player();
    stage.post(1_000, written("n1", Kind::Named));
    stage.at(1_000, sentence(1, 1, 1_000));
    stage.at(1_010, Event::RoundEnded { round: 1 });
    stage.at(
        30_000,
        Event::Switch {
            plain_after: None,
            speak_max: None,
        },
    );
    stage.until(80_000);
    let starts = stage.starts();
    assert_eq!(starts.len(), 2);
    let (at, start) = &starts[1];
    assert_eq!((*at, start.reason), (70_000, Reason::Silence));
    assert_eq!(start.situation.since_ai, Some(40_000));
    assert_eq!(start.situation.since_voice, None);
}
