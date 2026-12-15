use voice_engine::Heard;
use voice_floor::{Mode, Previous, Reason, Situation, Start};

use super::{INTERRUPTED, interrupted, tail, unsaid};

fn start(reason: Reason, since_voice: Option<u64>, since_ai: Option<u64>) -> Start {
    Start {
        round: 1,
        reason,
        lines: vec!["L1".to_string()],
        situation: Situation {
            mode: Mode::Active,
            hot: false,
            previous: Previous::Nothing,
            since_ai,
            since_voice,
            waiting: 0,
        },
    }
}

#[test]
fn every_reason_has_its_sentence() {
    let said = |reason| tail(&start(reason, Some(41_900), None), Some("阿青"), &[]);
    assert_eq!(
        said(Reason::Addressed).as_deref(),
        Some("阿青 just spoke to you.")
    );
    assert_eq!(
        said(Reason::Plain).as_deref(),
        Some("Text messages arrived.")
    );
    assert_eq!(said(Reason::Named), said(Reason::Plain));
    assert_eq!(said(Reason::Paid), said(Reason::Plain));
    assert_eq!(
        said(Reason::Unsure).as_deref(),
        Some(
            "It is unclear whether the last speech was meant for you. Calling stay_silent keeps you silent this turn."
        )
    );
    assert_eq!(
        said(Reason::Silence).as_deref(),
        Some("Nobody has spoken for 41 seconds. Calling stay_silent keeps you silent this turn.")
    );
    // 补上名字没有词的不写半句；有词的照写。
    assert_eq!(said(Reason::Thanks), None);
    let words = ["小林".to_string(), "阿青".to_string()];
    assert_eq!(
        tail(&start(Reason::Thanks, None, None), None, &words).as_deref(),
        Some("Your last reply did not say: 小林, 阿青.")
    );
}

#[test]
fn the_speaker_is_whoever_spoke_and_silence_falls_back_to_the_ai() {
    let unknown = tail(&start(Reason::Addressed, None, None), None, &[]);
    assert_eq!(unknown.as_deref(), Some("? just spoke to you."));
    let numbered = tail(&start(Reason::Addressed, None, None), Some("#3"), &[]);
    assert_eq!(numbered.as_deref(), Some("#3 just spoke to you."));
    // 从来没有人声时用离 AI 上次说完多久。
    let quiet = tail(&start(Reason::Silence, None, Some(90_000)), None, &[]);
    assert!(
        quiet
            .unwrap()
            .starts_with("Nobody has spoken for 90 seconds.")
    );
}

#[test]
fn the_interruption_note_keeps_the_assistants_wording() {
    let heard = Heard {
        done: vec!["第一句。".to_string(), "第二句。".to_string()],
        cut: Some("😀我们去".to_string()),
    };
    assert_eq!(
        interrupted(&heard),
        "The person cut in while you were speaking. They heard your reply up to: \u{201c}第二句。😀我们去\u{201d} The rest was not read aloud."
    );
    let only_cut = Heard {
        done: Vec::new(),
        cut: Some("半句".to_string()),
    };
    assert!(interrupted(&only_cut).contains("up to: \u{201c}半句\u{201d} The rest"));
    assert_eq!(
        interrupted(&Heard::default()),
        INTERRUPTED.replace("{heard}", "nothing.")
    );
}

#[test]
fn unsaid_sentences_are_quoted_in_order() {
    let texts = ["第三句。".to_string(), "第四句。".to_string()];
    assert_eq!(
        unsaid(&texts),
        "These sentences were prepared but not spoken: \u{201c}第三句。\u{201d} \u{201c}第四句。\u{201d}"
    );
}
