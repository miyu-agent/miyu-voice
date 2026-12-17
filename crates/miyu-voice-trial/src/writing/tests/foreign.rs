//! 主线上不是宿主开的轮（J22、J23、J26、X1）：主人在网页里往直播会话里打字、用斜杠命令。主线算忙；写出来的话是一段「主人」
//! 的话；没写字的（斜杠命令）只占着主线；结束了放出来；认不得的事件不动、不崩。

use serde_json::json;

use super::{MAIN, ended, event, post, respond, say, started, tool, writing};
use crate::writing::{Class, Do};

#[test]
fn a_turn_the_host_did_not_start_keeps_the_main_line_busy() {
    let mut writing = writing();
    assert!(event(&mut writing, 1, MAIN, started(50, &[7])).is_empty());
    assert!(writing.main_busy());
    assert_eq!(
        post(&mut writing, 2, 10, Class::Plain),
        [Do::Fork { job: 2 }]
    );
}

#[test]
fn what_it_writes_becomes_an_owner_unit_and_its_follow_ups_too() {
    let mut writing = writing();
    event(&mut writing, 1, MAIN, started(50, &[7]));
    let out = say(&mut writing, 2, MAIN, 50, "好的，马上。我");
    assert_eq!(
        out,
        [
            Do::Follow {
                id: "M50".to_string(),
                class: Class::Owner
            },
            Do::Ready {
                id: "M50".to_string()
            }
        ]
    );
    assert!(tool(&mut writing, 3, MAIN, 50).is_empty());
    let out = say(&mut writing, 4, MAIN, 50, "放好了。嗯");
    assert_eq!(
        out,
        [
            Do::Follow {
                id: "M50+1".to_string(),
                class: Class::Owner
            },
            Do::Ready {
                id: "M50+1".to_string()
            }
        ]
    );
}

#[test]
fn a_turn_without_words_makes_no_unit_and_frees_the_main_line_when_it_ends() {
    let mut writing = writing();
    event(&mut writing, 1, MAIN, started(50, &[]));
    let out = event(&mut writing, 2, MAIN, ended(50));
    assert!(out.is_empty(), "{out:?}");
    assert!(!writing.main_busy());
    let out = post(&mut writing, 3, 10, Class::Plain);
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![10])));
}

#[test]
fn events_it_does_not_know_change_nothing() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    for kind in ["session.cleared", "compaction.done", "something.new", ""] {
        let out = event(
            &mut writing,
            1,
            MAIN,
            json!({"kind": kind, "seq": 99, "turn": 3}),
        );
        assert!(out.is_empty(), "{kind}: {out:?}");
        let out = event(&mut writing, 1, "nobody", json!({"kind": kind}));
        assert!(out.is_empty(), "{kind}: {out:?}");
    }
    assert!(writing.main_busy());
    assert_eq!(writing.unfinished(), 1);
}
