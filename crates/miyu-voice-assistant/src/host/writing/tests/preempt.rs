//! 施工 LV-60 乙：主人说的轮（场控因为人声开的，`Reason::Addressed`）来了、主线被别的活占着。在写字的（没让出场）等它那一轮
//! 结束；让出场了、手里没有待播的句子、不是主人直接说的打断（推 `dropped preempted`，写好了没开轮的记「没说出来」）、接着开主人
//! 的轮；主人直接说的（担保了的、人发话开的外来的轮）不打断；人说话开的
//! 不打断、并进去（施工 LV-83）。不确定、安静太久、补谢开的轮不打断。

use voice_engine::Thought;
use voice_floor::Reason;

use super::{MAIN, ended, event, post, respond, say, started, started_by, tool, typed, writing};
use crate::host::writing::{Ask, Class, Do, Fact, In, Over, Why, Writing};

fn ok(job: u64) -> In {
    In::Responded {
        job,
        ok: true,
        events: Vec::new(),
    }
}

/// 场控开的一轮：回序号 30 的那一行。
fn round(round: u64, reason: Reason, direct: bool) -> In {
    In::Start {
        round,
        reason,
        lines: vec!["L1".to_string()],
        seqs: vec![30],
        direct,
    }
}

/// 第 1 件（序号 10，普通的文字）在主线上跑着，核心那一轮是 20。
fn running() -> Writing {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    writing.handle(1, ok(1));
    event(&mut writing, 2, MAIN, started(20, &[10]));
    writing
}

fn interrupted(turn: u64) -> serde_json::Value {
    serde_json::json!({"kind": "turn.ended", "seq": turn + 50, "turn": turn, "by": {"kind": "person"},
                       "body": {"reason": "interrupted"}})
}

/// 在写字的：不打断，等它那一轮结束（一两秒的事）再开主人的轮。等着的时候它让出场了（手里没有待播的句子）：照第二种打断。
#[test]
fn an_owner_round_waits_for_a_turn_that_is_still_writing() {
    let mut writing = running();
    say(&mut writing, 3, MAIN, 20, "我想想");
    let out = writing.handle(4, round(1, Reason::Addressed, false));
    assert!(out.is_empty(), "在写字的不打断 {out:?}");
    let out = event(&mut writing, 5, MAIN, ended(20));
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![30])));
    assert!(
        !out.iter().any(|todo| matches!(todo, Do::Interrupt { .. })),
        "{out:?}"
    );

    let mut writing = running();
    assert!(
        writing
            .handle(3, round(1, Reason::Addressed, false))
            .is_empty()
    );
    let out = tool(&mut writing, 4, MAIN, 20);
    assert_eq!(
        out,
        [
            Do::Withdraw {
                id: "T10".to_string()
            },
            Do::Interrupt {
                session: MAIN.to_string()
            },
            Do::Dropped {
                seq: 10,
                why: Why::Preempted
            },
            Do::Respond {
                job: 2,
                session: MAIN.to_string(),
                to: vec![30],
                msgs: Vec::new(),
                look: None,
                first: None,
                ask: Ask::Floor(Reason::Addressed),
                round: Some(1),
                direct: false,
                join: false,
            }
        ]
    );
}

/// 让出场了（在调工具，后续只写了半句、没报好）、不是主人直接说的：打断它那一轮，推 `dropped preempted`，主人的轮接着开；
/// 没说出来的半句等主线空了再记。打断的那一轮推来的结束不再动什么。
#[test]
fn an_owner_round_interrupts_a_yielded_turn_that_is_not_the_owners() {
    let mut writing = running();
    tool(&mut writing, 3, MAIN, 20);
    assert!(say(&mut writing, 4, MAIN, 20, "查到了一").is_empty());
    assert!(writing.main_busy());
    let out = writing.handle(5, round(1, Reason::Addressed, false));
    assert_eq!(
        out,
        [
            Do::Interrupt {
                session: MAIN.to_string()
            },
            Do::Dropped {
                seq: 10,
                why: Why::Preempted
            },
            Do::Respond {
                job: 2,
                session: MAIN.to_string(),
                to: vec![30],
                msgs: Vec::new(),
                look: None,
                first: None,
                ask: Ask::Floor(Reason::Addressed),
                round: Some(1),
                direct: false,
                join: false,
            }
        ]
    );
    assert!(event(&mut writing, 6, MAIN, interrupted(20)).is_empty());
    writing.handle(7, ok(2));
    assert_eq!(
        event(&mut writing, 8, MAIN, started(40, &[30])),
        [Do::Think(Thought::Started { round: 1 })]
    );
    let out = event(&mut writing, 9, MAIN, ended(40));
    assert_eq!(
        out,
        [
            Do::Think(Thought::Ended { round: 1 }),
            Do::Note(Fact::Unsaid(vec!["查到了一".to_string()]))
        ]
    );
}

/// 让出场了、手里还有报好了等着播的后续：不算空手，等它那一轮结束。
#[test]
fn an_owner_round_waits_for_a_yielded_turn_with_sentences_to_play() {
    let mut writing = running();
    tool(&mut writing, 3, MAIN, 20);
    let out = say(&mut writing, 4, MAIN, 20, "查到了。还");
    assert!(out.contains(&Do::Ready {
        id: "T10+1".to_string()
    }));
    tool(&mut writing, 5, MAIN, 20);
    let out = writing.handle(6, round(1, Reason::Addressed, false));
    assert!(out.is_empty(), "{out:?}");
    let out = event(&mut writing, 7, MAIN, ended(20));
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![30])));
}

/// 主人直接说的不打断：担保了的主人说的轮（并进去）、人发话开的外来的轮（等它），让出场了也一样。
#[test]
fn a_direct_turn_is_not_interrupted_by_an_owner_round() {
    let mut writing = writing();
    writing.handle(0, round(1, Reason::Addressed, true));
    writing.handle(1, ok(1));
    event(&mut writing, 2, MAIN, started(20, &[30]));
    tool(&mut writing, 3, MAIN, 20);
    // 引擎播完了它那一段：手里没有待播的句子了，只剩「主人直接说的」挡着。
    writing.handle(
        3,
        In::Over {
            round: 1,
            how: Over::Ended,
        },
    );
    // 施工 LV-83：它就是人说话开的，不等它做完，并进去；工具照样不停。
    for (at, of, direct) in [(4, 2, false), (5, 3, true)] {
        let out = writing.handle(at, round(of, Reason::Addressed, direct));
        assert_eq!(out[0], Do::Think(Thought::Ended { round: of }));
        assert!(
            matches!(&out[1..], [Do::Respond { job: 1, join: true, direct: of, .. }] if *of == direct),
            "{out:?}"
        );
    }

    let mut writing = super::writing();
    event(&mut writing, 0, MAIN, typed(7, "帮我查个东西"));
    event(&mut writing, 1, MAIN, started_by(50, 7));
    tool(&mut writing, 2, MAIN, 50);
    assert!(writing.main_busy());
    let out = writing.handle(3, round(1, Reason::Addressed, false));
    assert!(out.is_empty(), "{out:?}");
    let out = event(&mut writing, 4, MAIN, ended(50));
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![30])));
}

/// 不确定、安静太久、补谢开的轮不打断，照旧等那一轮结束。
#[test]
fn rounds_not_from_the_owner_do_not_interrupt() {
    for reason in [Reason::Unsure, Reason::Silence, Reason::Thanks] {
        let mut writing = running();
        tool(&mut writing, 3, MAIN, 20);
        let out = writing.handle(4, round(1, reason, false));
        assert!(out.is_empty(), "{reason:?}: {out:?}");
        let out = event(&mut writing, 5, MAIN, ended(20));
        assert!(
            matches!(&out[..], [.., Do::Respond { job: 2, .. }]),
            "{reason:?}: {out:?}"
        );
        assert!(
            !out.iter().any(|todo| matches!(
                todo,
                Do::Interrupt { .. }
                    | Do::Dropped {
                        why: Why::Preempted,
                        ..
                    }
            )),
            "{reason:?}: {out:?}"
        );
    }
}
