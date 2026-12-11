use serde_json::json;

use super::words::tail;
use super::{Notice, Step, save_avatar, text};

#[test]
fn every_step_reads_in_the_persons_language() {
    let heard = Notice::Heard("明天几点开会".to_string());
    assert_eq!(
        text(&heard, "zh", "Miyu"),
        ("在想…".to_string(), "你：明天几点开会".to_string())
    );
    assert_eq!(text(&heard, "en", "Miyu").1, "You: 明天几点开会");
    assert_eq!(text(&Notice::Listening, "ja", "Miyu").0, "聞いています");
    assert_eq!(
        text(&Notice::NotHeard, "fr", "Miyu").0,
        "Didn't catch that",
        "other languages fall back to English"
    );
    let speaking = Notice::Reply {
        text: "好的。".to_string(),
        done: false,
    };
    assert_eq!(
        text(&speaking, "zh", "小美").0,
        "小美 在说…",
        "signed with the persona's name"
    );
    let done = Notice::Reply {
        text: "好的。".to_string(),
        done: true,
    };
    assert_eq!(
        text(&done, "zh", "小美"),
        ("小美".to_string(), "好的。".to_string())
    );
}

#[test]
fn trouble_reaching_her_names_her() {
    let (title, _) = text(&Notice::Trouble(Step::Sending, String::new()), "en", "小美");
    assert_eq!(title, "Can't reach 小美");
}

#[test]
fn a_speech_failure_says_where_the_reply_went() {
    let (title, body) = text(
        &Notice::Trouble(Step::Speech, "no key".to_string()),
        "zh",
        "Miyu",
    );
    assert_eq!(title, "念不出来");
    assert!(
        body.starts_with("no key\n") && body.contains("通知"),
        "{body}"
    );
    let (_, body) = text(
        &Notice::Trouble(Step::Microphone, "busy".to_string()),
        "en",
        "Miyu",
    );
    assert_eq!(body, "busy");
}

#[test]
fn long_replies_keep_the_end() {
    assert_eq!(tail("abc", 5), "abc");
    assert_eq!(tail("一二三四五六", 3), "…四五六");
}

#[test]
fn only_settled_notices_pop_where_they_cannot_be_replaced() {
    assert!(Notice::Listening.passing());
    assert!(
        Notice::Reply {
            text: String::new(),
            done: false
        }
        .passing()
    );
    assert!(
        !Notice::Reply {
            text: String::new(),
            done: true
        }
        .passing()
    );
    assert!(!Notice::Heard(String::new()).passing());
    assert!(!Notice::ConversationOff.passing());
}

#[test]
fn an_avatar_is_saved_once_per_version_and_none_means_no_icon() {
    let dir = std::env::temp_dir().join(format!("miyu-avatar-test-{}", std::process::id()));
    let answer =
        json!({"avatar": "sha256:ab12cd", "media_type": "image/png", "data": "iVBORw0KGgo="});
    let path = save_avatar(&answer, &dir).unwrap();
    assert_eq!(path, dir.join("avatar-sha256ab12cd.png"));
    assert_eq!(std::fs::read(&path).unwrap(), b"\x89PNG\r\n\x1a\n");
    let none = json!({"avatar": null, "media_type": null, "data": null});
    assert_eq!(save_avatar(&none, &dir), None);
    let gif = json!({"avatar": "v", "media_type": "image/gif", "data": "R0lG"});
    assert_eq!(
        save_avatar(&gif, &dir),
        None,
        "only what the core accepts as an avatar"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Linux 的通知正文是标记（freedesktop 规范）：`&`、`<`、`>` 转义了才照原样显示，不吞字（审计 #124）。
#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn linux_notification_bodies_escape_markup() {
    assert_eq!(
        super::platform::escaped("Vec<T> & <b>x</b>"),
        "Vec&lt;T&gt; &amp; &lt;b&gt;x&lt;/b&gt;"
    );
    assert_eq!(super::platform::escaped("好的"), "好的");
}

/// 施工 VO-51（项目主人 12-02）：对话结束的通知只说结束了，不教怎么再开始（原来正文是「说出唤醒词，或者运行 miyu listen
/// 重新开始」）。
#[test]
fn the_end_notice_only_says_the_conversation_ended() {
    for (language, title) in [
        ("zh", "对话结束"),
        ("en", "Conversation ended"),
        ("ja", "会話を終了しました"),
    ] {
        let (shown, body) = text(&Notice::ConversationOff, language, "Miyu");
        assert_eq!(shown, title);
        assert_eq!(body, "", "{language}: no how-to in the body");
    }
}

/// 施工 VO-51（项目主人 12-02 拍板）：「对话开着」的通知也只说对话开着，不教怎么说、怎么结束（原来正文是「直接说话即可；
/// 30 秒没有说话会自动结束，也可以运行 miyu listen 结束」）。
#[test]
fn the_start_notice_only_says_the_conversation_is_on() {
    for (language, title) in [
        ("zh", "对话开着"),
        ("en", "Conversation on"),
        ("ja", "会話中"),
    ] {
        let (shown, body) = text(&Notice::ConversationOn, language, "Miyu");
        assert_eq!(shown, title);
        assert_eq!(body, "", "{language}: no how-to in the body");
    }
}

/// 施工 VL-1：余额或额度用完的标题直说是哪一步的余额不足（「朗读余额不足」这种），正文是对方说的原因；念不出来的照旧写回答
/// 在哪看。
#[test]
fn out_of_credit_says_which_balance_ran_out() {
    for (step, language, title) in [
        (Step::Speech, "zh", "朗读余额不足"),
        (Step::Speech, "en", "Out of credit for speech"),
        (Step::Speech, "ja", "読み上げの残高が足りません"),
        (Step::Recognition, "zh", "语音识别余额不足"),
        (Step::Model, "zh", "对话模型余额不足"),
        (Step::Model, "en", "Out of credit for the chat model"),
    ] {
        let (shown, body) = text(
            &Notice::OutOfCredit(step, "Insufficient Balance".to_string()),
            language,
            "Miyu",
        );
        assert_eq!(shown, title);
        assert!(body.starts_with("Insufficient Balance"), "{body}");
    }
    let (_, body) = text(
        &Notice::OutOfCredit(Step::Speech, "x".to_string()),
        "zh",
        "Miyu",
    );
    assert!(body.contains("通知"), "{body}");
    let (title, _) = text(&Notice::Trouble(Step::Model, "x".to_string()), "zh", "小美");
    assert_eq!(title, "小美 答不上来");
}

/// 施工 VL-1：Linux 上出错的那一条不被下一条换掉（原来每一条都换掉上一条，「在听」一弹，出错的那条就没了）；也不换掉一路进度
/// 的那一条。
#[test]
fn an_error_notice_is_not_replaced_by_the_next_one() {
    let mut slot = super::Slot::default();
    assert_eq!(slot.replacing(false), None);
    slot.shown(false, 1);
    assert_eq!(slot.replacing(false), Some(1), "progress follows along");
    assert_eq!(slot.replacing(true), None, "an error pops on its own");
    slot.shown(true, 2);
    assert_eq!(
        slot.replacing(false),
        Some(1),
        "the next progress replaces the progress, not the error"
    );
    assert!(Notice::Trouble(Step::Speech, String::new()).stays());
    assert!(Notice::OutOfCredit(Step::Speech, String::new()).stays());
    assert!(!Notice::Listening.stays());
    assert!(!Notice::NotHeard.stays());
}
