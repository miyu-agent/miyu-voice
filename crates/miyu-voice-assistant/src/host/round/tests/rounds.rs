//! 开轮带什么、怎么结束、等多久。

use serde_json::json;

use super::{
    Do, Respond, Stage, Tell, call, ended, ended_by, foreign, into, joined, joins, open, respond,
    returned, started, started_by, stop, tell, text, writes, wrote,
};
use crate::host::round::{FOREIGN, IDLE_MS, LINES_MAX, Open};

/// 一条能回的都没有，照那一句开。
fn by_fact(round: u64, to: &[u64]) -> Do {
    Do::Respond(Respond {
        fact: Some("note".into()),
        ..call(round, to)
    })
}

#[test]
fn lines_that_were_answered_once_open_no_turn_again() {
    let mut stage = Stage::new();
    stage.runs(1, &[10, 11], 50);
    stage.push(&ended(50, "error"));
    assert_eq!(stage.asks(2, &[10, 12]), [respond(2, &[12])]);
    stage.answers(&[60]);
    stage.pushes(&[started(60, &[12]), ended(60, "error")]);
    // 都当过触发了：照那一句开，画面照带。
    stage.on(|one| one.open(open(3, &[10, 12])));
    let out = stage.on(|one| one.looked(3, Some(70)));
    assert_eq!(out, [by_fact(3, &[70])]);
    // 照事实开的，核心的轮照回应认。
    stage.answers(&[71, 72]);
    assert_eq!(stage.push(&started_by(72, 71)), []);
    let out = stage.pushes(&writes(72, "好。"));
    assert_eq!(out, [text(3, "好。")]);
}

#[test]
fn a_round_that_was_refused_may_ask_for_the_same_lines() {
    let mut stage = Stage::new();
    stage.asks(1, &[10]);
    assert_eq!(stage.refuses(), [tell(1, Tell::Failed)]);
    assert_eq!(stage.asks(2, &[10]), [respond(2, &[10])]);
}

#[test]
fn what_opened_a_foreign_turn_never_goes_into_to() {
    // 回报、打的字不是旁听记下的，核心不收；安静期里打断了的一份，之后会交回来。
    let mut stage = Stage::new();
    stage.push(&started_by(50, 40));
    stage.on(|one| one.interrupt(FOREIGN + 1));
    stage.push(&ended(50, "interrupted"));
    assert_eq!(stage.asks(1, &[40, 41]), [respond(1, &[41])]);
}

#[test]
fn too_many_lines_leave_out_the_oldest() {
    let mut stage = Stage::new();
    let lines: Vec<u64> = (1..=70).collect();
    stage.on(|one| one.open(open(1, &lines)));
    let out = stage.on(|one| one.looked(1, Some(99)));
    let [Do::Respond(respond)] = &out[..] else {
        panic!("{out:?}");
    };
    assert_eq!(respond.to.len(), LINES_MAX + 1);
    assert_eq!(respond.to[..3], [99, 8, 9]);
}

#[test]
fn talking_to_it_alone_takes_the_sentence_only_without_lines() {
    let mut stage = Stage::new();
    let alone = |round| Open {
        tail: false,
        direct: true,
        ..open(round, &[10])
    };
    stage.on(|one| one.open(alone(1)));
    let out = stage.on(|one| one.looked(1, None));
    let direct = Respond {
        direct: true,
        ..call(1, &[10])
    };
    assert_eq!(out, [Do::Respond(direct)]);
    stage.answers(&[50]);
    stage.pushes(&[started(50, &[10]), ended(50, "error")]);
    stage.on(|one| one.open(alone(2)));
    let out = stage.on(|one| one.looked(2, None));
    assert_eq!(out, [by_fact(2, &[])], "照事实开的不担保是直接说的");
}

#[test]
fn a_round_ends_the_way_its_turn_did() {
    let ends = [
        ("completed", Tell::Ended),
        ("step_limit", Tell::Ended),
        ("error", Tell::Failed),
        ("aborted", Tell::Failed),
        ("restarted", Tell::Failed),
        ("interrupted", Tell::Failed),
    ];
    for (reason, how) in ends {
        let mut stage = Stage::new();
        stage.runs(1, &[10], 50);
        assert_eq!(stage.push(&ended(50, reason)), [tell(1, how)], "{reason}");
        assert_eq!(stage.push(&ended(50, reason)), []);
    }
    // 有人在界面里按了停止。
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    let out = stage.push(&ended_by(50, "interrupted", "person"));
    assert_eq!(out, [tell(1, Tell::Stopped)]);
}

#[test]
fn only_real_tools_count_as_work() {
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    let out = stage.push(&wrote(50, 49, &["stay_silent"]));
    assert_eq!(out, [tell(1, Tell::Next)]);
    let out = stage.push(&wrote(50, 49, &["web_search", "look"]));
    assert_eq!(out, [tell(1, Tell::Next), tell(1, Tell::Working)]);
}

/// 最后写的那一条里调了 `stay_silent` 的，报它选择不说；后面又写了别的不算。
#[test]
fn choosing_to_stay_silent_is_told_apart_from_an_end() {
    let chosen: &[&[&str]] = &[&["look"], &["stay_silent"]];
    let spoken: &[&[&str]] = &[&["stay_silent"], &[]];
    for (wrote_tools, how) in [(chosen, Tell::Silent), (spoken, Tell::Ended)] {
        let mut stage = Stage::new();
        stage.runs(1, &[10], 50);
        for tools in wrote_tools {
            stage.push(&wrote(50, 49, tools));
        }
        assert_eq!(stage.push(&ended(50, "completed")), [tell(1, how)]);
    }
}

#[test]
fn sixty_quiet_seconds_end_a_round_but_not_while_a_tool_runs() {
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    stage.push(&wrote(50, 49, &["shell", "look"]));
    stage.push(&returned(50, "look"));
    assert_eq!(stage.rounds.deadline(), None, "还有一个工具在跑");
    stage.now += 5 * IDLE_MS;
    stage.push(&returned(50, "shell"));
    assert_eq!(stage.rounds.deadline(), Some(stage.now + IDLE_MS));
    stage.now += IDLE_MS - 1;
    assert_eq!(stage.on(super::Rounds::tick), []);
    stage.now += 1;
    let out = stage.on(super::Rounds::tick);
    assert_eq!(out, [tell(1, Tell::Failed), stop(1)]);
    assert_eq!(stage.asks(2, &[11]), [respond(2, &[11])]);
}

#[test]
fn an_interrupted_round_that_never_ends_is_not_waited_for_long() {
    // 工具在跑的也一样：打断过了。
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    stage.push(&wrote(50, 49, &["shell"]));
    assert_eq!(stage.on(|one| one.interrupt(1)), [stop(1)]);
    assert_eq!(stage.asks(2, &[11]), []);
    stage.now += IDLE_MS;
    assert_eq!(stage.on(super::Rounds::tick), [respond(2, &[11])]);
}

#[test]
fn a_call_that_took_long_does_not_count_as_quiet() {
    let mut stage = Stage::new();
    stage.asks(1, &[10]);
    stage.now += 2 * IDLE_MS;
    stage.answers(&[50]);
    assert_eq!(stage.on(super::Rounds::tick), []);
    stage.push(&started(50, &[10]));
    let out = stage.pushes(&writes(50, "好。"));
    assert_eq!(out, [text(1, "好。")]);
}

#[test]
fn what_was_never_seen_to_open_fails() {
    // 收下了，那一轮一直没有推来。
    let mut stage = Stage::new();
    stage.asks(1, &[10]);
    stage.answers(&[50]);
    stage.now += IDLE_MS;
    let out = stage.on(super::Rounds::tick);
    assert_eq!(out, [tell(1, Tell::Failed), stop(1)]);
}

#[test]
fn a_join_goes_nowhere_without_its_round() {
    let mut stage = Stage::new();
    let out = stage.on(|one| one.join(1, 7, 11, false));
    assert_eq!(out, [joined(1, 7, false)]);
    stage.runs(1, &[10], 50);
    let out = stage.on(|one| one.join(1, 8, 10, false));
    assert_eq!(out, [joined(1, 8, true)], "它开的就是这一句");
}

#[test]
fn a_refused_join_stops_the_round() {
    // `voice-turn` 当没并进去的那一轮结束了，不会再来打断：真的停下它。正在用工具的不会自己结束。
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    stage.push(&wrote(50, 50, &["shell"]));
    stage.on(|one| one.join(1, 8, 12, false));
    let failed = tell(1, Tell::Failed);
    assert_eq!(stage.refuses(), [joined(1, 8, false), failed, stop(1)]);
    let out = stage.on(|one| one.join(1, 9, 13, false));
    assert_eq!(out, [joined(1, 9, false)]);
    assert_eq!(stage.asks(2, &[12, 13]), []);
    let out = stage.push(&ended(50, "interrupted"));
    assert_eq!(out, [respond(2, &[12, 13])]);
}

#[test]
fn words_join_a_foreign_turn_too() {
    let mut stage = Stage::new();
    let outside = FOREIGN + 1;
    let by = json!({"kind": "person"});
    stage.push(&json!({"kind": "message.user", "seq": 40, "by": by, "body": {}}));
    assert_eq!(
        stage.push(&started_by(50, 40)),
        [foreign(outside, 40, true)]
    );
    let out = stage.on(|one| one.join(outside, 7, 11, false));
    assert_eq!(out, [joins(outside, 7, 11)]);
    assert_eq!(stage.answers(&[51]), [joined(outside, 7, true)]);
}

#[test]
fn a_foreign_turn_between_a_round_and_what_joined_it_reads_both() {
    // 第 1 轮正好结束，外面开了一轮；并进去的那句等它结束了才另开。
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    stage.on(|one| one.join(1, 7, 11, false));
    stage.answers(&[70]);
    assert_eq!(stage.push(&ended(50, "completed")), []);
    let outside = FOREIGN + 1;
    let out = stage.push(&started_by(60, 40));
    assert_eq!(out, [tell(1, Tell::Ended), foreign(outside, 40, false)]);
    assert_eq!(stage.push(&ended(60, "completed")), []);
    stage.push(&started(70, &[11]));
    let out = stage.pushes(&writes(70, "听到了。"));
    assert_eq!(out, [text(outside, "听到了。")]);
    let out = stage.push(&ended(70, "completed"));
    assert_eq!(out, [tell(outside, Tell::Ended)]);
}

#[test]
fn a_turn_that_ran_before_the_session_was_followed_is_read_once_joined() {
    let mut stage = Stage::new();
    assert_eq!(stage.pushes(&writes(50, "没有人要的。")), []);
    stage.asks(1, &[10]);
    stage.answers(&[51]);
    assert_eq!(stage.push(&into(50, 51, &[10])), []);
    let out = stage.pushes(&writes(50, "好。"));
    assert_eq!(out, [text(1, "好。")]);
}

#[test]
fn what_is_overheard_is_not_typed() {
    let mut stage = Stage::new();
    let by = json!({"kind": "external", "owner": true});
    let body = json!({"venue": {"ambient": true}});
    stage.push(&json!({"kind": "message.user", "seq": 40, "by": by, "body": body}));
    let out = stage.push(&started_by(50, 40));
    assert_eq!(out, [foreign(FOREIGN + 1, 40, false)]);
}

#[test]
fn a_compaction_says_nothing_and_is_let_finish() {
    let compaction = json!({"kind": "turn.started", "seq": 50, "turn": 50, "body": {}});
    for ends in [true, false] {
        let mut stage = Stage::new();
        assert_eq!(stage.push(&compaction.clone()), []);
        assert_eq!(stage.asks(1, &[10]), []);
        let out = if ends {
            stage.push(&ended(50, "completed"))
        } else {
            // 一直没有动静：不再等它，也不去停它。
            stage.now += IDLE_MS;
            stage.on(super::Rounds::tick)
        };
        assert_eq!(out, [respond(1, &[10])]);
    }
}

#[test]
fn the_voice_of_the_say_tool_is_fetched() {
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    stage.push(&wrote(50, 49, &["say"]));
    let sent = json!([{"voice": true, "blob": "b1"}]);
    let body = json!({"call_id": "say", "sent": sent});
    let out = stage.push(&json!({"kind": "tool.result", "turn": 50, "body": body}));
    let [Do::Fetch { sent, .. }] = &out[..] else {
        panic!("{out:?}");
    };
    assert_eq!((sent.round, sent.blob.as_str()), (1, "b1"));
    assert_eq!(sent.text, "念这一句");
}

#[test]
fn without_a_session_nothing_opens() {
    let mut stage = Stage::new();
    stage.on(|one| one.open(open(1, &[10])));
    let out = stage.on(|one| one.switch(None));
    assert_eq!(out, [tell(1, Tell::Failed)]);
    let out = stage.on(|one| one.open(open(2, &[10])));
    assert_eq!(out, [tell(2, Tell::Failed)]);
}
