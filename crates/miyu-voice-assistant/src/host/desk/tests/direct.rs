//! 施工 LV-12 乙、LV-91 第 3 条：主人直接叫 AI 做的轮向核心担保 `direct`：交给它的全是主人说的（声音认出来、把握「确定」，或者主人自己
//! 打的字），并且叫了名字或者按了键。差一个就不带。只带事实开始的不带。并进的照同样的条件。

use serde_json::{Value, json};
use voice_engine::Line;
use voice_hear::Confidence;

use super::{begin, desk, hear, line, params, rig, started, text};
use crate::host::desk::{SPOKEN, Work};
use crate::host::words::since::Kind;

/// 记下这几行，`owners` 标着主人，开一轮回它们，交回 `session.respond` 的参数。
fn respond(owners: &[&str], lines: &[Line]) -> Value {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = desk(&client);
    *shared.owners.lock().unwrap() = owners.iter().map(ToString::to_string).collect();
    desk.handle(Work::Open);
    let mut ids = Vec::new();
    for (n, line) in (1..).zip(lines) {
        hear(&mut desk, n, line.clone());
        ids.push(SPOKEN + n);
    }
    begin(&mut desk, 1, &ids);
    params(&core, "session.respond").pop().unwrap()
}

/// 叫了名字的一句。
fn called(speaker: &str) -> Line {
    Line {
        named: true,
        ..line(speaker, "小满，看一下")
    }
}

#[test]
fn an_owner_calling_it_is_direct() {
    let pressed = Line {
        pressed: true,
        ..line("阿青", "看一下")
    };
    for lines in [
        vec![called("阿青"), line("阿青", "就这个")],
        vec![pressed],
        // 施工 LV-33：几个主人的放在一起也算。
        vec![called("小林"), line("阿青", "我也问")],
    ] {
        let params = respond(&["阿青", "小林"], &lines);
        assert_eq!(params["direct"], true, "{params}");
    }
}

/// 主播对旁边的人说「把那个文件删了」，不能带着权限去做。
#[test]
fn one_condition_short_is_not_direct() {
    let likely = Line {
        confidence: Confidence::Likely,
        ..called("阿青")
    };
    for (owners, lines) in [
        (vec!["阿青"], vec![line("阿青", "把那个文件删了")]),
        (vec!["阿青"], vec![called("阿青"), line("#2", "我也问")]),
        (vec!["阿青"], vec![likely]),
        (vec![], vec![called("阿青")]),
    ] {
        let params = respond(&owners, &lines);
        assert_eq!(params.get("direct"), None, "{params}");
    }
}

/// 弹幕放在一起就不担保；当过触发、只带事实开始的也不带。
#[test]
fn a_chat_or_a_bare_note_is_not_direct() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    hear(&mut desk, 1, called("阿青"));
    text(&mut desk, 40, Kind::Chat, false);
    begin(&mut desk, 1, &[SPOKEN + 1, 40]);
    super::push(&mut desk, "s1", started(99, &[10, 40]));
    super::push(&mut desk, "s1", super::ended(99, "completed"));
    begin(&mut desk, 2, &[SPOKEN + 1]);
    let responds = params(&core, "session.respond");
    assert_eq!(responds[0]["to"], json!([10, 40]));
    assert_eq!(responds[0].get("direct"), None);
    assert!(responds[1].get("facts").is_some());
    assert_eq!(responds[1].get("direct"), None);
}

/// 并进正在跑的一轮：照同样的条件。
#[test]
fn a_join_follows_the_same_rule() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    for (n, line) in (1..).zip([line("#2", "问一下"), called("阿青"), called("#2")]) {
        hear(&mut desk, n, line);
    }
    begin(&mut desk, 1, &[SPOKEN + 1]);
    for id in [SPOKEN + 2, SPOKEN + 3] {
        desk.handle(Work::Join { round: 1, id });
    }
    let directs = params(&core, "session.respond");
    let directs: Vec<bool> = directs.iter().map(|one| one["direct"] == true).collect();
    assert_eq!(directs, [false, true, false]);
}
