//! 分派（J1～J6、J10～J14、J16）：主线空着用主线、忙着分叉、都占着等；场控开的轮先、能多用一条支线；`busy`；开轮失败重来、
//! 超过次数撤掉；还没让出场的太久没动静收住。

use voice_engine::Thought;
use voice_floor::Reason;

use super::{MAIN, ended, event, post, respond, started, text, writing};
use crate::host::writing::{Ask, Class, Do, In, Refused, Why};

#[test]
fn a_text_on_an_idle_main_line_is_answered_on_the_main_line() {
    let mut writing = writing();
    let out = post(&mut writing, 10, 7, Class::Plain);
    assert_eq!(
        out,
        [Do::Respond {
            job: 1,
            session: MAIN.to_string(),
            to: vec![7],
            msgs: vec!["m7".to_string()],
            ask: Ask::Text(Class::Plain),
            round: None,
            direct: false,
            join: false,
        }]
    );
    assert!(writing.main_busy());
}

#[test]
fn a_text_while_the_main_line_is_busy_forks_a_lane_and_the_fifth_waits() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    for (seq, job) in [(11, 2), (12, 3), (13, 4)] {
        let out = post(&mut writing, 0, seq, Class::Named);
        assert_eq!(out, [Do::Fork { job }]);
    }
    let out = post(&mut writing, 0, 14, Class::Plain);
    assert!(out.is_empty(), "主线和三条支线都占着：等着 {out:?}");
    assert_eq!(writing.lanes_writing(), 3);
    // 主线这一轮结束：放出来，等着的那一件在主线上开轮。
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 2, MAIN, started(20, &[10]));
    let out = event(&mut writing, 3, MAIN, ended(20));
    assert_eq!(respond(&out), Some((5, MAIN.to_string(), vec![14])));
}

#[test]
fn three_unfinished_texts_make_the_fourth_unpaid_one_busy_but_not_a_paid_one() {
    // 施工 LV-47：默认的上限从 8 改成 3。
    let mut writing = super::with(crate::host::writing::Limits::default());
    for seq in 1..=3 {
        post(&mut writing, 0, seq, Class::Plain);
    }
    assert_eq!(writing.unfinished(), 3);
    assert_eq!(writing.text(0, text(4, Class::Plain)), Err(Refused::Busy));
    assert_eq!(writing.text(0, text(4, Class::Named)), Err(Refused::Busy));
    assert!(writing.text(0, text(5, Class::Paid)).is_ok());
}

/// 施工 LV-47：被人声打断、场控留着的单位在宿主这边还没播完（没有交来这一轮的结束），照样算进 `busy` 的数。
#[test]
fn a_unit_whose_round_was_parked_still_counts_toward_busy() {
    let mut writing = super::with(crate::host::writing::Limits::default());
    post(&mut writing, 0, 1, Class::Plain);
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    super::event(&mut writing, 2, super::MAIN, super::started(20, &[1]));
    super::say(&mut writing, 3, super::MAIN, 20, "第一句。第二句。");
    super::event(&mut writing, 4, super::MAIN, super::ended(20));
    writing.handle(
        5,
        In::Start {
            round: 1,
            reason: Reason::Plain,
            lines: vec!["T1".to_string()],
            seqs: vec![1],
            direct: false,
        },
    );
    // 场控播了一句、被人声打断留着：宿主收不到任何事（没有打断，没有结束）。
    post(&mut writing, 6, 2, Class::Plain);
    post(&mut writing, 6, 3, Class::Plain);
    assert_eq!(writing.unfinished(), 3);
    assert_eq!(writing.text(7, text(4, Class::Plain)), Err(Refused::Busy));
}

#[test]
fn a_floor_round_goes_before_waiting_texts_and_may_use_a_fourth_lane() {
    let mut writing = writing();
    for seq in 10..=14 {
        post(&mut writing, 0, seq, Class::Plain);
    }
    assert_eq!(writing.lanes_writing(), 3);
    let out = writing.handle(
        1,
        In::Start {
            round: 1,
            reason: Reason::Addressed,
            lines: vec!["L1".to_string()],
            seqs: vec![30],
            direct: true,
        },
    );
    // 场控开的那一件（第 6 件）分叉第四条支线；等着的文字（第 5 件）照旧等。
    assert_eq!(out, [Do::Fork { job: 6 }]);
    assert_eq!(writing.lanes_writing(), 4);
    let out = writing.handle(
        2,
        In::Start {
            round: 2,
            reason: Reason::Silence,
            lines: Vec::new(),
            seqs: Vec::new(),
            direct: false,
        },
    );
    assert!(out.is_empty(), "第五条支线不给：{out:?}");
}

#[test]
fn a_direct_floor_round_on_an_idle_main_line_tells_the_engine_first() {
    let mut writing = writing();
    let out = writing.handle(
        5,
        In::Start {
            round: 3,
            reason: Reason::Addressed,
            lines: vec!["L1".to_string()],
            seqs: vec![30],
            direct: true,
        },
    );
    assert_eq!(
        out,
        [
            Do::Think(Thought::Direct { round: 3 }),
            Do::Respond {
                job: 1,
                session: MAIN.to_string(),
                to: vec![30],
                msgs: Vec::new(),
                ask: Ask::Floor(Reason::Addressed),
                round: Some(3),
                direct: true,
                join: false,
            }
        ]
    );
    // 核心那一轮开始了：绑着的这一段交 `Started`，之后的字直接交引擎。
    let out = event(&mut writing, 6, MAIN, started(40, &[30]));
    assert_eq!(out, [Do::Think(Thought::Started { round: 3 })]);
    let out = super::say(&mut writing, 7, MAIN, 40, "好的，");
    assert_eq!(
        out,
        [Do::Think(Thought::Text {
            round: 3,
            text: "好的，".to_string()
        })]
    );
}

#[test]
fn a_facts_only_floor_round_responds_without_to() {
    let mut writing = writing();
    let out = writing.handle(
        5,
        In::Start {
            round: 4,
            reason: Reason::Thanks,
            lines: vec!["T9".to_string()],
            seqs: Vec::new(),
            direct: false,
        },
    );
    assert_eq!(respond(&out), Some((1, MAIN.to_string(), Vec::new())));
    // 只有事实的一轮：照开轮回应的 `events` 认（施工 LV-43，另见 `claim.rs`）。
    writing.handle(
        5,
        In::Responded {
            job: 1,
            ok: true,
            events: vec![40, 41],
        },
    );
    let out = event(&mut writing, 6, MAIN, super::started_by(41, 40));
    assert_eq!(out, [Do::Think(Thought::Started { round: 4 })]);
}

#[test]
fn a_refused_respond_is_retried_and_after_three_retries_withdrawn() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    for attempt in 1..=3 {
        let out = writing.handle(
            attempt,
            In::Responded {
                job: 1,
                ok: false,
                events: Vec::new(),
            },
        );
        assert_eq!(
            respond(&out),
            Some((1, MAIN.to_string(), vec![10])),
            "retry {attempt}"
        );
    }
    let out = writing.handle(
        4,
        In::Responded {
            job: 1,
            ok: false,
            events: Vec::new(),
        },
    );
    assert_eq!(
        out,
        [
            Do::Withdraw {
                id: "T10".to_string()
            },
            Do::Dropped {
                seq: 10,
                why: Why::Failed
            }
        ]
    );
    assert!(!writing.main_busy());
    assert_eq!(writing.unfinished(), 0);
}

#[test]
fn a_responded_job_is_running_and_keeps_the_main_line_until_its_turn_ends() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    assert!(writing.main_busy());
    event(&mut writing, 2, MAIN, started(20, &[10]));
    assert!(writing.main_busy());
    event(&mut writing, 3, MAIN, ended(20));
    assert!(!writing.main_busy());
}

#[test]
fn a_job_with_no_events_for_60_seconds_before_yielding_is_cancelled() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    assert!(writing.handle(59_999, In::Tick).is_empty());
    let out = writing.handle(60_000, In::Tick);
    assert_eq!(
        out,
        [
            Do::Interrupt {
                session: MAIN.to_string()
            },
            Do::Withdraw {
                id: "T10".to_string()
            },
            Do::Dropped {
                seq: 10,
                why: Why::Timeout
            }
        ]
    );
    // 主人直接说的不收。
    let mut writing = super::writing();
    writing.handle(
        0,
        In::Start {
            round: 1,
            reason: Reason::Addressed,
            lines: vec!["L1".to_string()],
            seqs: vec![30],
            direct: true,
        },
    );
    assert!(writing.handle(600_000, In::Tick).is_empty());
}
