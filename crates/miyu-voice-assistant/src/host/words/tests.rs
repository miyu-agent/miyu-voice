use voice_engine::Heard;

use super::{interrupted, lost, unsaid};

mod people;

/// 三样事实各写一次：打断的还是让它停的、听到了哪里、哪几句没念。让它停的不写还可以怎么做。
#[test]
fn a_reply_that_did_not_finish_is_told_in_one_note() {
    let heard = Heard {
        done: vec!["第一句。".to_string(), "第二句。".to_string()],
        cut: Some("😀我们去".to_string()),
        rest: "外面。".to_string(),
        stopped: false,
    };
    let fourth = ["第四句。".to_string()];
    assert_eq!(
        interrupted(&heard, &fourth),
        "You were interrupted while speaking. Your reply was heard up to \u{201c}第二句。😀我们去\u{201d}. Not spoken: \u{201c}外面。\u{201d} \u{201c}第四句。\u{201d}. Changing it, going on with it and dropping it are all fine."
    );
    let stopped = Heard {
        stopped: true,
        ..heard
    };
    assert_eq!(
        interrupted(&stopped, &[]),
        "You were told to stop. Your reply was heard up to \u{201c}第二句。😀我们去\u{201d}. Not spoken: \u{201c}外面。\u{201d}."
    );
    let whole = Heard {
        done: vec!["第一句。".to_string()],
        ..Heard::default()
    };
    let text = interrupted(&whole, &[]);
    assert!(
        text.contains("\u{201c}第一句。\u{201d}. The rest was not spoken. Changing"),
        "{text}"
    );
    let nothing = Heard {
        stopped: true,
        ..Heard::default()
    };
    let nothing = interrupted(&nothing, &[]);
    assert_eq!(
        nothing,
        "You were told to stop. None of your reply was heard."
    );
}

#[test]
fn unsaid_sentences_are_quoted_in_order() {
    let texts = ["第三句。".to_string(), "第四句。".to_string()];
    assert_eq!(
        unsaid(&texts),
        "Nobody heard these sentences you prepared: \u{201c}第三句。\u{201d} \u{201c}第四句。\u{201d}. Whether they still fit depends on what was said since: a message someone else answered is finished, one that nobody answered is still open."
    );
    // 念不出来的只写事实。
    assert_eq!(
        lost(&texts),
        "These sentences were prepared but not spoken: \u{201c}第三句。\u{201d} \u{201c}第四句。\u{201d}."
    );
}
