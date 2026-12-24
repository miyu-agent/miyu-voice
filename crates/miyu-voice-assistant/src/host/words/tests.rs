use voice_engine::Heard;

use super::{INTERRUPTED, interrupted, unsaid};

mod people;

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
