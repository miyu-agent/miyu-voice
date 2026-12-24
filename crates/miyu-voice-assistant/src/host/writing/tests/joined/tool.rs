//! 在调工具的时候人又说了一句（施工 LV-83）：并进去，工具不停；以前写好没出声的等着换，换不成照旧念。

use voice_floor::{Reason, Took};

use super::super::{MAIN, ended, event, respond, say, started, started_by, writing};
use super::{
    answered, calls, interrupts, joined, merge, ok, over, returned, revised, running, start, took,
    unit,
};
use crate::host::writing::{Do, Fact, In, Over};

/// 在调工具（已经让出场，说过「我查一下」还没出声）：并进去，工具不停；工具回来写的念新的，以前的不要。后面选择不说的念以前的。
#[test]
fn a_line_during_a_tool_joins_and_the_old_words_wait() {
    for (said, keep) in [("看到了。能", false), ("（不插话。）", true), ("", true)] {
        let mut writing = running();
        say(&mut writing, 3, MAIN, 32, "我查一下。");
        assert_eq!(calls(&mut writing, 4, 32, 32, "history"), [over(1)]);
        let out = merge(&mut writing, 5, 1, 33, true);
        assert_eq!(out[0], took(1, Took::In));
        assert_eq!(interrupts(&out), 0, "{out:?}");
        assert!(
            matches!(&out[..], [.., Do::Respond { job: 1, to, join: true, direct: true, .. }] if *to == [33]),
            "{out:?}"
        );
        joined(&mut writing, 6, 32, 34, 33);
        assert!(returned(&mut writing, 5_000, 32).is_empty());
        let out = say(&mut writing, 5_001, MAIN, 32, said);
        let new = [vec![revised(1, false)], unit("R1+1").to_vec()].concat();
        assert_eq!(out, if keep { Vec::new() } else { new });
        answered(&mut writing, 5_002, 32, 34, None);
        let out = event(&mut writing, 5_003, MAIN, ended(32));
        assert_eq!(
            out,
            if keep {
                vec![revised(1, true)]
            } else {
                Vec::new()
            }
        );
    }
}

/// 朗读工具不让出场：说过的一句、它交来的语音都是以前的；工具回来以后写的另起一段，念新的。
#[test]
fn what_comes_after_the_say_tool_replaces_what_it_said() {
    let mut writing = running();
    say(&mut writing, 3, MAIN, 32, "画面进不来。");
    assert!(calls(&mut writing, 4, 32, 32, "say").is_empty());
    assert_eq!(merge(&mut writing, 5, 1, 33, true)[0], took(1, Took::In));
    joined(&mut writing, 6, 32, 34, 33);
    returned(&mut writing, 7, 32);
    assert_eq!(
        say(&mut writing, 9, MAIN, 32, "看到了。能"),
        [vec![over(1), revised(1, false)], unit("R1+1").to_vec()].concat()
    );
}

/// 工具跑着的时候场控那一轮早就收尾了（一句都没说）：新开的一轮不另写，并进去，工具不停；不是主人直接说的也一样。做完了接着说。
#[test]
fn a_new_round_during_a_tool_joins_the_work_instead_of_stopping_it() {
    let mut writing = writing();
    let first = In::Start {
        round: 1,
        reason: Reason::Addressed,
        lines: vec!["L30".to_string()],
        seqs: vec![30],
        direct: false,
    };
    writing.handle(0, first);
    writing.handle(1, ok(1));
    event(&mut writing, 2, MAIN, started(32, &[30]));
    calls(&mut writing, 3, 32, 32, "history");
    let how = Over::Ended;
    writing.handle(4, In::Over { round: 1, how });
    let out = start(&mut writing, 5, 2, &[33]);
    assert_eq!(out[0], over(2));
    assert_eq!(interrupts(&out), 0, "{out:?}");
    assert!(
        matches!(&out[1..], [Do::Respond { job: 1, to, join: true, .. }] if *to == [33]),
        "{out:?}"
    );
    joined(&mut writing, 6, 32, 34, 33);
    returned(&mut writing, 7, 32);
    assert_eq!(say(&mut writing, 8, MAIN, 32, "查到了。明"), unit("R1+1"));
}

/// 工具回来正在写、又来了一句：在写的那一次没有听过它，报好了的撤回来、接着写的不报；核心为它另开的一轮写出来了，换上，以前
/// 的记「没说出来」。那一轮选择不说的，以前的重新报好。
#[test]
fn words_written_after_the_tool_but_before_the_line_wait_too() {
    for silent in [false, true] {
        let mut writing = running();
        calls(&mut writing, 3, 32, 32, "history");
        let how = Over::Ended;
        writing.handle(4, In::Over { round: 1, how });
        returned(&mut writing, 5, 32);
        assert_eq!(say(&mut writing, 6, MAIN, 32, "查到了。明"), unit("R1+1"));
        let out = start(&mut writing, 7, 2, &[35]);
        let withdraw = Do::Withdraw {
            id: "R1+1".to_string(),
        };
        assert!(out.contains(&withdraw), "{out:?}");
        joined(&mut writing, 8, 32, 36, 35);
        assert!(say(&mut writing, 9, MAIN, 32, "天下雨。带").is_empty());
        answered(&mut writing, 10, 32, 33, None);
        assert!(event(&mut writing, 11, MAIN, ended(32)).is_empty());
        assert!(event(&mut writing, 12, MAIN, started_by(40, 36)).is_empty());
        if !silent {
            let out = say(&mut writing, 13, MAIN, 40, "带伞吧。外");
            assert_eq!(out, unit("R1+2"));
        }
        answered(&mut writing, 14, 40, 40, None);
        let out = event(&mut writing, 15, MAIN, ended(40));
        if silent {
            assert_eq!(out, unit("R1+1"));
        } else {
            let lost = vec!["查到了。明天下雨。带".to_string()];
            assert_eq!(out, [Do::Note(Fact::Unsaid(lost))]);
        }
    }
}

/// 并进来的时候在写的那一次还一个字都没有写出来：它后来写的也没有听过这一句，一样等着换。
#[test]
fn words_that_start_after_the_line_but_did_not_hear_it_wait_too() {
    let mut writing = running();
    calls(&mut writing, 3, 32, 32, "history");
    let how = Over::Ended;
    writing.handle(4, In::Over { round: 1, how });
    returned(&mut writing, 5, 32);
    start(&mut writing, 6, 2, &[35]);
    joined(&mut writing, 7, 32, 36, 35);
    assert!(say(&mut writing, 8, MAIN, 32, "查到了。明").is_empty());
    answered(&mut writing, 9, 32, 33, None);
    event(&mut writing, 10, MAIN, ended(32));
    event(&mut writing, 11, MAIN, started_by(40, 36));
    assert_eq!(say(&mut writing, 12, MAIN, 40, "带伞吧。外"), unit("R1+2"));
}

/// 连着并进来两句，后面选择不说：念离现在最近的那一批（听过第一句写的），隔了两句的不要，记「没说出来」。
#[test]
fn of_several_batches_only_the_latest_is_the_fallback() {
    let mut writing = running();
    calls(&mut writing, 3, 32, 32, "history");
    let how = Over::Ended;
    writing.handle(4, In::Over { round: 1, how });
    returned(&mut writing, 5, 32);
    say(&mut writing, 6, MAIN, 32, "查到了。明");
    calls(&mut writing, 7, 32, 33, "history");
    start(&mut writing, 8, 2, &[35]);
    joined(&mut writing, 9, 32, 36, 35);
    returned(&mut writing, 10, 32);
    assert!(say(&mut writing, 11, MAIN, 32, "带伞吧").is_empty());
    start(&mut writing, 12, 3, &[37]);
    joined(&mut writing, 13, 32, 38, 37);
    assert!(say(&mut writing, 14, MAIN, 32, "。外").is_empty());
    answered(&mut writing, 15, 32, 37, None);
    event(&mut writing, 16, MAIN, ended(32));
    event(&mut writing, 17, MAIN, started_by(40, 38));
    answered(&mut writing, 18, 40, 40, None);
    let out = event(&mut writing, 19, MAIN, ended(40));
    assert_eq!(out[..2], unit("R1+2"));
    let lost = vec!["查到了。明".to_string()];
    assert_eq!(out[2..], [Do::Note(Fact::Unsaid(lost))]);
}

/// 被打断以后再开的一轮在等工具做完，这时人又对 AI 说了一句：并进在做的那一件，它以前写好的后续等着换；等着的那一轮照旧只回
/// 它自己的那一句。
#[test]
fn a_line_for_a_waiting_round_joins_the_work_it_waits_for() {
    let mut writing = running();
    calls(&mut writing, 3, 32, 32, "history");
    let how = Over::Ended;
    writing.handle(4, In::Over { round: 1, how });
    returned(&mut writing, 5, 32);
    say(&mut writing, 6, MAIN, 32, "查到了。明");
    let cut_off = In::Start {
        round: 2,
        reason: Reason::CutOff,
        lines: vec!["L35".to_string()],
        seqs: vec![35],
        direct: false,
    };
    assert!(writing.handle(7, cut_off).is_empty());
    let out = merge(&mut writing, 8, 2, 36, true);
    let withdraw = Do::Withdraw {
        id: "R1+1".to_string(),
    };
    assert_eq!(
        out[..3],
        [took(2, Took::In), revised(2, true), withdraw],
        "{out:?}"
    );
    assert!(
        matches!(&out[3..], [Do::Respond { job: 1, to, join: true, .. }] if *to == [36]),
        "{out:?}"
    );
    joined(&mut writing, 9, 32, 37, 36);
    answered(&mut writing, 10, 32, 34, None);
    event(&mut writing, 11, MAIN, ended(32));
    event(&mut writing, 12, MAIN, started_by(40, 37));
    say(&mut writing, 13, MAIN, 40, "带伞吧。外");
    let out = event(&mut writing, 14, MAIN, ended(40));
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![35])));
}

/// 写完了、还没轮到播的后续没有听过这一句：撤掉，记「没说出来」，再去写。
#[test]
fn a_finished_follow_up_that_was_not_said_yet_is_written_again() {
    let mut writing = running();
    calls(&mut writing, 3, 32, 32, "history");
    let how = Over::Ended;
    writing.handle(4, In::Over { round: 1, how });
    returned(&mut writing, 5, 32);
    say(&mut writing, 6, MAIN, 32, "查到了。");
    event(&mut writing, 7, MAIN, ended(32));
    assert_eq!(
        start(&mut writing, 8, 2, &[35])[..2],
        [
            Do::Withdraw {
                id: "R1+1".to_string()
            },
            Do::Note(Fact::Unsaid(vec!["查到了。".to_string()]))
        ]
    );
}

/// 并进去的请求和那一轮的结束撞在一起：核心为它另开一轮，写的照样念。一直没有开的、核心不收的，不再等，念以前的。`known`：
/// 核心在那一轮结束以前就记下它并进来了（另开的一轮带的是那一条的序号）；那一次请求连一条回答都没有写完就结束了的也一样。
#[test]
fn a_line_that_joins_just_as_the_turn_ends_is_not_lost() {
    for known in [false, true] {
        let late = || {
            let mut writing = running();
            say(&mut writing, 3, MAIN, 32, "我查一下。");
            calls(&mut writing, 4, 32, 32, "history");
            returned(&mut writing, 5, 32);
            merge(&mut writing, 6, 1, 33, true);
            if known {
                joined(&mut writing, 7, 32, 34, 33);
            }
            assert!(event(&mut writing, 7, MAIN, ended(32)).is_empty());
            writing
        };
        let mut writing = late();
        let next = if known {
            started_by(40, 34)
        } else {
            started(40, &[33])
        };
        assert!(event(&mut writing, 8, MAIN, next).is_empty());
        let new = [vec![revised(1, false)], unit("R1+1").to_vec()].concat();
        assert_eq!(say(&mut writing, 9, MAIN, 40, "看到了。能"), new);
        assert!(writing.handle(60_000, In::Tick).is_empty());

        let mut writing = late();
        assert!(writing.handle(10_006, In::Tick).is_empty());
        assert_eq!(writing.handle(10_007, In::Tick), [revised(1, true)]);
        assert_eq!(writing.writing(), 0, "主线空出来了");

        let mut writing = late();
        let refused = In::Responded {
            job: 1,
            ok: false,
            events: Vec::new(),
        };
        assert_eq!(writing.handle(8, refused), [revised(1, true)]);
        assert_eq!(writing.writing(), 0);
    }
}
