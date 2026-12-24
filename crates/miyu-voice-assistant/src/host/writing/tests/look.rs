//! 施工 LV-79：场景给得了画面的，每一轮开轮以前先要一张，恰好一次；要的时候主线算忙，核心那一轮还没开。

use serde_json::json;
use voice_floor::Reason;

use super::{MAIN, arrive, ended, event, invite, post, say, started, writing};
use crate::host::writing::{Class, Do, Fact, In, Why, Writing};

fn with_look() -> Writing {
    let mut writing = writing();
    writing.set_look(true);
    writing
}

fn asks(job: u64, to: &[u64]) -> Do {
    Do::Look {
        job,
        session: MAIN.to_string(),
        to: to.to_vec(),
    }
}

fn looked(writing: &mut Writing, now: u64, job: u64, look: Option<u64>) -> Vec<Do> {
    writing.handle(now, In::Looked { job, look })
}

/// 交回的事里开轮的那一件：回的几条、画面、「只回这几条」。
fn responds(out: &[Do]) -> Vec<(Vec<u64>, Option<u64>, Vec<String>)> {
    out.iter()
        .filter_map(|todo| match todo {
            Do::Respond { to, look, msgs, .. } => Some((to.clone(), *look, msgs.clone())),
            _ => None,
        })
        .collect()
}

fn floor(writing: &mut Writing, reason: Reason, seqs: &[u64]) -> Vec<Do> {
    writing.handle(
        0,
        In::Start {
            round: 7,
            reason,
            lines: seqs.iter().map(|seq| format!("L{seq}")).collect(),
            seqs: seqs.to_vec(),
            direct: false,
        },
    )
}

/// 每种原因的轮：先要画面，要回来才开轮，画面另放一格，不在「只回这几条」里；没有画面的照常开。
#[test]
fn every_kind_of_round_asks_for_a_picture_once_before_it_starts() {
    let texts = [Class::Paid, Class::Named, Class::Plain, Class::Owner];
    for (class, look) in texts.into_iter().zip([Some(50), None, Some(50), Some(50)]) {
        let mut writing = with_look();
        assert_eq!(post(&mut writing, 0, 10, class), [asks(1, &[10])]);
        let out = looked(&mut writing, 5, 1, look);
        assert_eq!(
            responds(&out),
            [(vec![10], look, vec!["m10".to_string()])],
            "{class:?}"
        );
        assert_eq!(out.len(), 1);
    }
    for (reason, seqs) in [
        (Reason::Addressed, vec![10]),
        (Reason::CutOff, vec![10, 11]),
        (Reason::Unsure, vec![10]),
        (Reason::Silence, vec![]),
        (Reason::Thanks, vec![]),
    ] {
        let mut writing = with_look();
        assert_eq!(floor(&mut writing, reason, &seqs), [asks(1, &seqs)]);
        let out = looked(&mut writing, 5, 1, Some(50));
        assert_eq!(responds(&out), [(seqs, Some(50), vec![])], "{reason:?}");
    }
}

/// 场景没说给得了画面的不要；并进正在跑的一轮的也不要。
#[test]
fn no_picture_is_asked_for_without_a_scene_that_gives_one_or_when_joining() {
    let mut writing = writing();
    let out = post(&mut writing, 0, 10, Class::Named);
    assert_eq!(responds(&out), [(vec![10], None, vec!["m10".to_string()])]);

    let mut writing = with_look();
    floor(&mut writing, Reason::Addressed, &[10]);
    looked(&mut writing, 1, 1, Some(50));
    event(&mut writing, 2, MAIN, started(60, &[10, 50]));
    let out = writing.handle(
        3,
        In::Merge {
            round: 7,
            seqs: vec![61],
            direct: false,
            quiet: false,
        },
    );
    assert_eq!(responds(&out), [(vec![61], None, vec![])]);
    assert_eq!(out.len(), 2, "并进去了，再去说");
}

/// 核心照序号排，画面是触发条：照样认得是哪一件的轮，写的话报给它的单位，说完了照样收尾。只带事实开的轮带上画面以后也一样。
#[test]
fn the_turn_is_recognized_when_the_picture_is_its_trigger() {
    let turn = |to: &[u64]| json!({"kind": "turn.started", "seq": 60, "turn": 60, "body": {"trigger": 50, "triggers": to}});
    let mut writing = with_look();
    post(&mut writing, 0, 10, Class::Named);
    looked(&mut writing, 1, 1, Some(50));
    event(&mut writing, 2, MAIN, turn(&[10, 50]));
    let ready = Do::Ready {
        id: "T10".to_string(),
    };
    assert_eq!(say(&mut writing, 3, MAIN, 60, "看到了。好"), [ready]);
    event(&mut writing, 4, MAIN, ended(60));
    assert!(!writing.main_busy());

    let mut writing = with_look();
    floor(&mut writing, Reason::Silence, &[]);
    looked(&mut writing, 1, 1, Some(50));
    let out = event(&mut writing, 2, MAIN, turn(&[50]));
    assert!(
        matches!(&out[..], [Do::Think(thought)] if thought.round() == 7),
        "{out:?}"
    );
}

/// 要画面的时候主线算忙：别的不开，也不再要第二张；要回来开了轮，晚到的、重复的回音不管。
#[test]
fn nothing_else_starts_while_the_picture_is_on_its_way() {
    let mut writing = with_look();
    post(&mut writing, 0, 10, Class::Named);
    assert!(writing.main_busy());
    assert!(floor(&mut writing, Reason::Addressed, &[11]).is_empty());
    assert!(writing.handle(1, In::Tick).is_empty());
    // 主播的话排在文字前面：画面回来的时候先轮到它（它自己也要一张），那一条接着等，不用再要。
    assert_eq!(looked(&mut writing, 2, 1, Some(50)), [asks(2, &[11])]);
    let out = looked(&mut writing, 3, 2, None);
    assert_eq!(responds(&out), [(vec![11], None, vec![])]);
    for job in [1, 2, 9] {
        assert!(looked(&mut writing, 4, job, Some(51)).is_empty());
    }
}

/// 等画面的时候收回：核心那一轮还没开，不打断，那几条也没当过触发；晚到的画面不开轮，下一次请再要一张。
#[test]
fn a_recall_while_waiting_for_the_picture_leaves_nothing_behind() {
    let mut writing = with_look();
    post(&mut writing, 0, 10, Class::Plain);
    let recall = In::Recall {
        id: "T10".to_string(),
    };
    assert!(writing.handle(1, recall).is_empty(), "没有要打断的");
    assert!(!writing.main_busy());
    assert!(looked(&mut writing, 2, 1, Some(50)).is_empty());
    arrive(&mut writing, 3, 12, Class::Plain);
    assert_eq!(invite(&mut writing, 4, &[10, 12]), [asks(2, &[10, 12])]);
}

/// 等画面的时候让它停、换场景：同样不打断，那一条推 `dropped`；晚到的画面不开轮。
#[test]
fn hush_and_a_scene_change_while_waiting_for_the_picture_start_nothing() {
    let switch = In::Switch {
        main: Some("other".to_string()),
    };
    for (input, why) in [(In::Hush, Why::Stopped), (switch, Why::Switched)] {
        let mut writing = with_look();
        post(&mut writing, 0, 10, Class::Named);
        assert_eq!(writing.handle(1, input), [Do::Dropped { seq: 10, why }]);
        assert!(!writing.main_busy());
        assert!(looked(&mut writing, 2, 1, Some(50)).is_empty());
    }
}

/// 等的时候别处开了一轮（主人在网页里打字）：等那一轮结束再开，不再要第二张。那时攒着的事实先记。
#[test]
fn a_turn_started_elsewhere_goes_first() {
    let mut writing = with_look();
    post(&mut writing, 0, 10, Class::Named);
    event(&mut writing, 1, MAIN, started(30, &[29]));
    assert!(looked(&mut writing, 2, 1, Some(50)).is_empty());
    writing.handle(
        3,
        In::Unsaid {
            round: 1,
            texts: Vec::new(),
        },
    );
    let out = event(&mut writing, 4, MAIN, ended(30));
    assert_eq!(
        responds(&out),
        [(vec![10], Some(50), vec!["m10".to_string()])]
    );
    assert!(!out.iter().any(|todo| matches!(todo, Do::Look { .. })));
    assert!(!out.contains(&Do::Note(Fact::Unsaid(Vec::new()))));
}

/// 回音一直不来（事情在路上丢了）：5 秒以后当没有画面，照常开轮。
#[test]
fn a_picture_that_never_comes_is_given_up_after_5_seconds() {
    let mut writing = with_look();
    post(&mut writing, 0, 10, Class::Named);
    assert!(writing.handle(4_999, In::Tick).is_empty());
    let out = writing.handle(5_000, In::Tick);
    assert_eq!(responds(&out), [(vec![10], None, vec!["m10".to_string()])]);
}

/// 开轮被拒了重来：不再要画面，也不带上一次的（说不准拒的就是它）。
#[test]
fn a_refused_round_is_tried_again_without_the_picture() {
    let mut writing = with_look();
    post(&mut writing, 0, 10, Class::Named);
    looked(&mut writing, 1, 1, Some(50));
    let out = writing.handle(
        2,
        In::Responded {
            job: 1,
            ok: false,
            events: Vec::new(),
        },
    );
    assert_eq!(responds(&out), [(vec![10], None, vec!["m10".to_string()])]);
    assert_eq!(out.len(), 1);
}
