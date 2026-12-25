//! 方案第 5 节的表，一种情形一条。

use super::{Item, Kind, TAIL_MAX, since};

fn item(kind: Kind, msg: &str) -> Item {
    Item {
        kind,
        msg: msg.to_string(),
        named: false,
        pressed: false,
        unheard: false,
        waited: 0,
    }
}

fn items(kind: Kind, msgs: &[&str]) -> Vec<Item> {
    msgs.iter().map(|msg| item(kind, msg)).collect()
}

/// 场景里的一轮：去掉外面的标记。
#[track_caller]
fn said(items: &[Item], names: &[&str]) -> String {
    let names: Vec<String> = names.iter().map(ToString::to_string).collect();
    bare(&since(items, &names, true).unwrap())
}

#[track_caller]
fn bare(text: &str) -> String {
    let inner = text.strip_prefix("<turn-note>");
    let inner = inner.and_then(|text| text.strip_suffix("</turn-note>"));
    inner.unwrap().to_string()
}

#[test]
fn only_spoken_lines() {
    let one = items(Kind::Spoken, &["a-12"]);
    assert_eq!(
        since(&one, &[], true).unwrap(),
        "<turn-note>New since your last turn: 1 spoken line (msg=a-12). Calling stay_silent keeps you silent this turn.</turn-note>"
    );
}

#[test]
fn spoken_lines_and_chat() {
    // 照种类写，不管先后怎么混着来。
    let mut both = items(Kind::Chat, &["101", "102", "104"]);
    (both[0].waited, both[2].waited) = (76, 3);
    both.splice(1..1, items(Kind::Spoken, &["a-12", "a-13"]));
    assert_eq!(
        since(&both, &[], true).unwrap(),
        "<turn-note>New since your last turn: 2 spoken lines (msg=a-12, a-13) and 3 chat messages (msg=101 sent 76 s ago, 102 sent 0 s ago, 104 sent 3 s ago). Calling stay_silent keeps you silent this turn. Chat messages someone else has answered, even in part, are finished; nothing is said about them. Once a reply of yours is spoken, the other ones it leaves out are not handed to you again.</turn-note>"
    );
}

#[test]
fn a_gift_or_a_paid_message() {
    let mut paid = items(Kind::Chat, &["101", "102"]);
    paid.extend(items(Kind::Paid, &["103"]));
    assert_eq!(
        said(&paid, &[]),
        "New since your last turn: 2 chat messages (msg=101 sent 0 s ago, 102 sent 0 s ago) and 1 gift or paid message (msg=103). Chat messages someone else has answered, even in part, are finished; nothing is said about them. Once a reply of yours is spoken, the other ones it leaves out are not handed to you again."
    );
    paid.extend(items(Kind::Spoken, &["a-1"]));
    assert_eq!(
        said(&paid, &[]),
        "New since your last turn: 1 spoken line (msg=a-1), 2 chat messages (msg=101 sent 0 s ago, 102 sent 0 s ago) and 1 gift or paid message (msg=103). Chat messages someone else has answered, even in part, are finished; nothing is said about them. Once a reply of yours is spoken, the other ones it leaves out are not handed to you again."
    );
}

/// 只来了一条弹幕，没有别的可漏：只写别人答过的不用管。
#[test]
fn a_single_chat_message_has_nothing_to_leave_out() {
    let mut one = items(Kind::Chat, &["101"]);
    one[0].waited = 9;
    assert_eq!(
        said(&one, &[]),
        "New since your last turn: 1 chat message (msg=101). Calling stay_silent keeps you silent this turn. Chat messages someone else has answered, even in part, are finished; nothing is said about them."
    );
}

/// 叫了名字的弹幕夹在一串人话里（模拟直播 `lv91-1` 的 D10）。
#[test]
fn a_viewer_calls_its_name_among_spoken_lines() {
    let mut all = items(Kind::Chat, &["9", "12"]);
    (all[0].waited, all[1].waited, all[1].named) = (76, 34, true);
    all.extend(items(Kind::Spoken, &["a-67", "a-68"]));
    all[3].named = true;
    assert_eq!(
        said(&all, &[]),
        "New since your last turn: 2 spoken lines (msg=a-67, a-68) and 2 chat messages (msg=9 sent 76 s ago, 12 sent 34 s ago). Calling stay_silent keeps you silent this turn. Chat messages someone else has answered, even in part, are finished; nothing is said about them. Once a reply of yours is spoken, the other ones it leaves out are not handed to you again. Your name was called in msg=12, a-68."
    );
}

#[test]
fn its_name_was_called() {
    let mut lines = items(Kind::Spoken, &["a-11", "a-12"]);
    lines[1].named = true;
    assert_eq!(
        said(&lines, &[]),
        "New since your last turn: 2 spoken lines (msg=a-11, a-12). Calling stay_silent keeps you silent this turn. Your name was called in msg=a-12."
    );
}

#[test]
fn the_talk_key_was_pressed() {
    let mut lines = items(Kind::Spoken, &["a-12"]);
    (lines[0].named, lines[0].pressed) = (true, true);
    assert_eq!(
        said(&lines, &[]),
        "New since your last turn: 1 spoken line (msg=a-12). Calling stay_silent keeps you silent this turn. Your name was called in msg=a-12. The talk key was pressed before msg=a-12."
    );
}

#[test]
fn a_name_was_not_read_last_time() {
    assert_eq!(
        said(&items(Kind::Paid, &["103"]), &["云朵", "</turn-note>"]),
        "New since your last turn: 1 gift or paid message (msg=103). Your last reply did not say the name of the sender of a gift or paid message: 云朵, ＜/turn-note＞."
    );
}

/// 上一次的回答没有人听到的（规则 2、7）：不写成新来的；新来的照旧写。
#[test]
fn a_reply_that_nobody_heard() {
    let mut all = items(Kind::Chat, &["101"]);
    all[0].unheard = true;
    all[0].waited = 21;
    assert_eq!(
        said(&all, &[]),
        "You wrote a reply to 1 chat message (msg=101), but nobody heard a full sentence of it. Calling stay_silent keeps you silent this turn. Chat messages someone else has answered, even in part, are finished; nothing is said about them."
    );
    all.extend(items(Kind::Spoken, &["a-12"]));
    assert_eq!(
        said(&all, &[]),
        "New since your last turn: 1 spoken line (msg=a-12). You wrote a reply to 1 chat message (msg=101 sent 21 s ago), but nobody heard a full sentence of it. Calling stay_silent keeps you silent this turn. Chat messages someone else has answered, even in part, are finished; nothing is said about them. Once a reply of yours is spoken, the other ones it leaves out are not handed to you again."
    );
    all.extend(items(Kind::Chat, &["102"]));
    all.extend(items(Kind::Paid, &["103"]));
    all[3].unheard = true;
    assert_eq!(
        said(&all, &["云朵"]),
        "New since your last turn: 1 spoken line (msg=a-12) and 1 chat message (msg=102 sent 0 s ago). You wrote a reply to 1 chat message (msg=101 sent 21 s ago) and 1 gift or paid message (msg=103), but nobody heard a full sentence of it. Chat messages someone else has answered, even in part, are finished; nothing is said about them. Once a reply of yours is spoken, the other ones it leaves out are not handed to you again. Your last reply did not say the name of the sender of a gift or paid message: 云朵."
    );
}

#[test]
fn a_report_or_a_typed_message_given_back() {
    let back = [item(Kind::Report, ""), item(Kind::Typed, "")];
    assert_eq!(
        said(&back, &[]),
        "New since your last turn: 1 typed message and 1 report from a subagent. Calling stay_silent keeps you silent this turn."
    );
    let two = [item(Kind::Report, ""), item(Kind::Report, "")];
    assert_eq!(
        said(&two, &[]),
        "New since your last turn: 2 reports from subagents. Calling stay_silent keeps you silent this turn."
    );
}

#[test]
fn a_conversation_after_the_wake_word_cannot_stay_silent() {
    // 平常不带，几条都当过触发的时候用它开轮。
    let lines = items(Kind::Spoken, &["a-12"]);
    assert_eq!(
        bare(&since(&lines, &[], false).unwrap()),
        "New since your last turn: 1 spoken line (msg=a-12)."
    );
}

#[test]
fn nothing_new_has_no_sentence() {
    assert_eq!(since(&[], &["云朵".to_string()], true), None);
}

#[test]
fn chat_that_does_not_fit_is_counted() {
    let long = |n: usize| format!("{n}-{}", "9".repeat(60));
    let chat: Vec<Item> = (101..141).map(|n| item(Kind::Chat, &long(n))).collect();
    let mut all = items(Kind::Spoken, &["a-12", "a-13"]);
    all.extend(chat);
    assert_eq!(
        said(&all, &[]),
        format!(
            "New since your last turn: 2 spoken lines (msg=a-12, a-13) and 40 chat messages from msg={} on. Calling stay_silent keeps you silent this turn. Chat messages someone else has answered, even in part, are finished; nothing is said about them. Once a reply of yours is spoken, the other ones it leaves out are not handed to you again.",
            long(101)
        )
    );
}

#[test]
fn it_always_fits() {
    // 人话、付费的自己就放不下，要补的名字也太多。
    let long = |n: usize| format!("{n}-{}", "9".repeat(60));
    let mut all: Vec<Item> = (0..40).map(|n| item(Kind::Spoken, &long(n))).collect();
    for item in &mut all {
        item.named = true;
    }
    all.extend((40..63).map(|n| item(Kind::Paid, &long(n))));
    let names: Vec<String> = (0..63).map(|n| format!("{n}{}", "云".repeat(20))).collect();
    let text = since(&all, &names, true).unwrap();
    assert!(
        text.len() <= TAIL_MAX && text.len() > TAIL_MAX - 70,
        "{}",
        text.len()
    );
    let head = format!(
        "New since your last turn: 40 spoken lines from msg={} on and 23 gift or paid messages from msg={} on. Your name was called in msg={}. Your last reply did not say",
        long(0),
        long(40),
        long(39)
    );
    let text = bare(&text);
    assert!(text.starts_with(&head), "{text}");
    assert!(
        text.contains(&names[20]) && !text.contains(&names[62]),
        "{text}"
    );
}
