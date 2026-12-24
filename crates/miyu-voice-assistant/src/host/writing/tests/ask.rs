//! 施工 LV-70：文字交来先等着，场控请了才写；普通的几条合成一轮；写的时候、播以前收回；不回了的、丢了的推 `dropped`；场上有
//! 别的在说的时候请来的不写。每一条文字最后不是说了，就是推了恰好一次 `dropped`。

use voice_engine::Thought;
use voice_floor::Reason;

use super::{
    MAIN, arrive, ended, event, invite, post, respond, say, started, started_by, tool, writing,
};
use crate::host::writing::{Ask, Class, Do, Fact, In, Over, Why, Writing};

fn ok(job: u64) -> In {
    In::Responded {
        job,
        ok: true,
        events: Vec::new(),
    }
}

fn recall(writing: &mut Writing, now: u64, unit: &str) -> Vec<Do> {
    writing.handle(
        now,
        In::Recall {
            id: unit.to_string(),
        },
    )
}

/// 场控为文字单位开了轮。
fn open(writing: &mut Writing, now: u64, round: u64, lines: &[&str]) -> Vec<Do> {
    writing.handle(
        now,
        In::Start {
            round,
            reason: Reason::Plain,
            lines: lines.iter().map(ToString::to_string).collect(),
            seqs: Vec::new(),
            direct: false,
        },
    )
}

fn dropped(out: &[Do]) -> Vec<(u64, Why)> {
    out.iter()
        .filter_map(|todo| match todo {
            Do::Dropped { seq, why } => Some((*seq, *why)),
            _ => None,
        })
        .collect()
}

/// 三条普通的（序号 10、11、12）请来合成一件，在主线上跑着（核心的第 20 轮）。
fn three_running() -> Writing {
    let mut writing = writing();
    for seq in 10..=12 {
        assert!(arrive(&mut writing, 0, seq, Class::Plain).is_empty());
    }
    let out = invite(&mut writing, 5, &[10, 11, 12]);
    assert_eq!(
        out,
        [Do::Respond {
            job: 1,
            session: MAIN.to_string(),
            to: vec![10, 11, 12],
            msgs: ["m10", "m11", "m12"].map(String::from).to_vec(),
            look: None,
            first: Some(10),
            ask: Ask::Text(Class::Plain),
            round: None,
            direct: false,
            join: false,
        }]
    );
    writing.handle(6, ok(1));
    event(&mut writing, 7, MAIN, started(20, &[10, 11, 12]));
    writing
}

#[test]
fn texts_are_not_written_until_the_floor_asks() {
    for class in [Class::Plain, Class::Named, Class::Paid] {
        let mut writing = writing();
        assert!(arrive(&mut writing, 0, 10, class).is_empty());
        assert!(writing.handle(1, In::Tick).is_empty());
        assert_eq!(writing.writing(), 0);
        let counted = usize::from(class != Class::Plain);
        assert_eq!(writing.unfinished(), counted, "{class:?}");
        let out = invite(&mut writing, 2, &[10]);
        assert_eq!(respond(&out), Some((1, MAIN.to_string(), vec![10])));
        assert_eq!(writing.unfinished(), 1);
    }
    // 主人自己打的：一到就写，算主人直接说的。
    let mut writing = writing();
    let out = arrive(&mut writing, 0, 10, Class::Owner);
    assert!(
        matches!(&out[..], [Do::Respond { to, direct: true, ask: Ask::Text(Class::Owner), .. }] if *to == [10]),
        "{out:?}"
    );
}

#[test]
fn three_texts_asked_for_together_are_one_unit_and_all_settle_when_it_stays_silent() {
    let mut writing = three_running();
    assert_eq!(writing.unfinished(), 1);
    // 写出一句：照头一条的编号报好，开轮以后交出去。
    let mut spoken = three_running();
    assert_eq!(
        say(&mut spoken, 8, MAIN, 20, "一起回了。嗯"),
        [Do::Ready {
            id: "T10".to_string()
        }]
    );
    let out = open(&mut spoken, 9, 1, &["T10", "T11", "T12"]);
    assert_eq!(out[0], Do::Think(Thought::Started { round: 1 }));
    // 它选择不说：三条都收尾。
    let out = event(&mut writing, 8, MAIN, ended(20));
    assert_eq!(
        out,
        [
            Do::Withdraw {
                id: "T10".to_string()
            },
            Do::Dropped {
                seq: 10,
                why: Why::Silent
            },
            Do::Dropped {
                seq: 11,
                why: Why::Silent
            },
            Do::Dropped {
                seq: 12,
                why: Why::Silent
            },
        ]
    );
}

/// 收不住、开不成、被主人打断：合在一起的几条各推一次。
#[test]
fn every_text_of_a_unit_is_dropped_once_when_it_fails() {
    let mut writing = three_running();
    let out = writing.handle(70_000, In::Tick);
    let all = |why| [(10, why), (11, why), (12, why)];
    assert_eq!(dropped(&out), all(Why::Timeout));

    let mut writing = three_running();
    tool(&mut writing, 8, MAIN, 20);
    let out = writing.handle(
        9,
        In::Start {
            round: 1,
            reason: Reason::Addressed,
            lines: vec!["L1".to_string()],
            seqs: vec![30],
            direct: false,
        },
    );
    assert_eq!(dropped(&out), all(Why::Preempted));

    let mut writing = three_running();
    let out = writing.handle(8, In::Hush);
    assert_eq!(dropped(&out), all(Why::Stopped));
}

/// 还在写的收回：打断它自己那一轮，写了的半句记「没说出来」；这几条回来，下一次和新来的一起请，头一轮推来的结束不动什么。写过的
/// 在核心里当过触发，再写时不放进 `to`，只写在「只回这几条」里。
#[test]
fn recalling_a_unit_being_written_interrupts_its_own_turn_and_it_is_asked_for_again() {
    let mut writing = three_running();
    say(&mut writing, 8, MAIN, 20, "我觉得");
    let out = recall(&mut writing, 9, "T10");
    assert_eq!(
        out,
        [
            Do::Interrupt {
                session: MAIN.to_string()
            },
            Do::Note(Fact::Unsaid(vec!["我觉得".to_string()]))
        ]
    );
    assert_eq!((writing.writing(), writing.unfinished()), (0, 0));
    assert!(event(&mut writing, 10, MAIN, ended(20)).is_empty());
    arrive(&mut writing, 11, 13, Class::Plain);
    let out = invite(&mut writing, 12, &[10, 11, 12, 13]);
    let Do::Respond {
        to, msgs, first, ..
    } = &out[0]
    else {
        panic!("{out:?}");
    };
    assert_eq!((to, *first), (&vec![13], Some(10)));
    assert_eq!(msgs, &["m10", "m11", "m12", "m13"]);
    writing.handle(13, ok(2));
    event(&mut writing, 14, MAIN, started(30, &[13]));
    assert_eq!(
        say(&mut writing, 15, MAIN, 30, "重新写的。嗯"),
        [Do::Ready {
            id: "T10".to_string()
        }]
    );
}

/// 收回以后重新写、只带事实开的那一轮（没有新来的）：它选择不说、开不成、太久没动静，这几条照样各推恰好一次 `dropped`。
#[test]
fn a_unit_written_again_from_facts_alone_settles_every_text_once() {
    let again = || {
        let mut writing = three_running();
        recall(&mut writing, 9, "T10");
        let out = invite(&mut writing, 10, &[10, 11, 12]);
        assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![])));
        writing
    };
    let all = |why| [(10, why), (11, why), (12, why)];
    let answer = |ok| In::Responded {
        job: 2,
        ok,
        events: vec![70, 71],
    };
    let mut writing = again();
    writing.handle(11, answer(true));
    event(&mut writing, 12, MAIN, started_by(71, 70));
    let out = event(&mut writing, 13, MAIN, ended(71));
    assert_eq!(dropped(&out), all(Why::Silent));

    let mut writing = again();
    writing.handle(11, answer(true));
    event(&mut writing, 12, MAIN, started_by(71, 70));
    let out = writing.handle(60_012, In::Tick);
    assert_eq!(dropped(&out), all(Why::Timeout));

    let mut writing = again();
    let tries: Vec<Do> = (0..4)
        .flat_map(|turn| writing.handle(11 + turn, answer(false)))
        .collect();
    assert_eq!(dropped(&tries), all(Why::Failed));
}

/// 写好了、场控还没开轮的收回：那一轮已经结束了，不打断别人。
#[test]
fn recalling_a_finished_unit_interrupts_nothing() {
    let mut writing = three_running();
    say(&mut writing, 8, MAIN, 20, "写好了。");
    event(&mut writing, 9, MAIN, ended(20));
    let out = recall(&mut writing, 10, "T10");
    assert_eq!(out, [Do::Note(Fact::Unsaid(vec!["写好了。".to_string()]))]);
    // 晚到的收回、不认得的收回什么都不动。
    assert!(recall(&mut writing, 11, "T10").is_empty());
    assert!(recall(&mut writing, 11, "T99").is_empty());
}

/// 主线还没轮到它（后台的活占着）就收回：没写过，什么都不用打断、不用记。
#[test]
fn recalling_a_unit_that_has_not_started_only_puts_it_back() {
    let mut writing = writing();
    post(&mut writing, 0, 9, Class::Named);
    writing.handle(1, ok(1));
    event(&mut writing, 2, MAIN, started(20, &[9]));
    tool(&mut writing, 3, MAIN, 20);
    assert!(post(&mut writing, 4, 10, Class::Plain).is_empty(), "主线忙");
    assert!(recall(&mut writing, 5, "T10").is_empty());
    assert!(
        respond(&event(&mut writing, 6, MAIN, ended(20))).is_none(),
        "收回了的不开"
    );
    let out = invite(&mut writing, 7, &[10]);
    assert_eq!(
        respond(&out).map(|(_, _, to)| to),
        Some(vec![10]),
        "没写过：照旧放进 `to`"
    );
}

/// 场控开了轮、一句还没播的收回：打断还在跑的那一轮；引擎交回的「没说出来」记下；那一轮到头以前不写下一次的，到头了才写。
#[test]
fn recalling_a_unit_whose_round_has_opened_waits_for_that_round_to_close() {
    let mut writing = three_running();
    say(&mut writing, 8, MAIN, 20, "先写好的一句。还");
    open(&mut writing, 9, 1, &["T10", "T11", "T12"]);
    assert_eq!(
        recall(&mut writing, 10, "T10"),
        [Do::Interrupt {
            session: MAIN.to_string()
        }]
    );
    let out = writing.handle(
        11,
        In::Unsaid {
            round: 1,
            texts: vec!["先写好的一句。".to_string()],
        },
    );
    assert_eq!(
        out,
        [Do::Note(Fact::Unsaid(vec!["先写好的一句。".to_string()]))]
    );
    assert!(
        invite(&mut writing, 12, &[10, 11, 12]).is_empty(),
        "那一轮还没到头"
    );
    let out = writing.handle(
        13,
        In::Over {
            round: 1,
            how: Over::Cancelled,
        },
    );
    // 一条新的都没有：只带事实开轮，照开轮回应的 `events` 认上。
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![])));
    assert_eq!(dropped(&out), []);
    let answer = In::Responded {
        job: 2,
        ok: true,
        events: vec![70, 71],
    };
    writing.handle(14, answer);
    event(&mut writing, 15, MAIN, started_by(71, 70));
    assert_eq!(
        say(&mut writing, 16, MAIN, 71, "重新写的。嗯"),
        [Do::Ready {
            id: "T10".to_string()
        }]
    );
}

/// 收回和让出场在路上碰上：场控收回的时候这一件已经进了后台；照样停下，报好了的后续撤掉。
#[test]
fn recalling_a_unit_that_just_yielded_also_withdraws_its_follow_up() {
    let mut writing = three_running();
    tool(&mut writing, 8, MAIN, 20);
    say(&mut writing, 9, MAIN, 20, "查到了。嗯");
    let out = recall(&mut writing, 10, "T10");
    assert!(
        out.contains(&Do::Withdraw {
            id: "T10+1".to_string()
        }),
        "{out:?}"
    );
    assert!(out.contains(&Do::Interrupt {
        session: MAIN.to_string()
    }));
    assert_eq!(dropped(&out), []);
}

/// 场控请的，这里已经收了尾的不写；一条都不认得的撤掉那个单位，不让场控一直等。
#[test]
fn an_invitation_for_settled_texts_is_withdrawn() {
    let mut writing = writing();
    assert_eq!(
        invite(&mut writing, 0, &[10]),
        [Do::Withdraw {
            id: "T10".to_string()
        }]
    );
    arrive(&mut writing, 1, 11, Class::Plain);
    let out = invite(&mut writing, 2, &[10, 11]);
    assert_eq!(respond(&out).map(|(_, _, to)| to), Some(vec![11]));
    // 单位的编号照场控的（头一条的）。
    writing.handle(3, ok(1));
    event(&mut writing, 4, MAIN, started(20, &[11]));
    assert_eq!(
        say(&mut writing, 5, MAIN, 20, "回第十一条。嗯"),
        [Do::Ready {
            id: "T10".to_string()
        }]
    );
}

#[test]
fn late_lost_and_cleared_texts_are_dropped_once() {
    let mut writing = writing();
    for seq in 10..=12 {
        arrive(&mut writing, 0, seq, Class::Plain);
    }
    arrive(&mut writing, 0, 13, Class::Named);
    let late = |ids: &[&str]| In::Late {
        ids: ids.iter().map(ToString::to_string).collect(),
    };
    let out = writing.handle(1, late(&["T10", "T99"]));
    assert_eq!(dropped(&out), [(10, Why::Late)]);
    assert!(writing.handle(2, late(&["T10"])).is_empty(), "只推一次");
    // 场控一直没有动静（事情在路上丢了）：普通的 90 秒以后不回了；点名的留着。
    assert!(writing.handle(89_999, In::Tick).is_empty());
    let out = writing.handle(90_000, In::Tick);
    assert_eq!(dropped(&out), [(11, Why::Late), (12, Why::Late)]);
    // 「让它停」、换场景：等着的也推。
    let out = writing.handle(90_001, In::Hush);
    assert_eq!(dropped(&out), [(13, Why::Stopped)]);
    let mut writing = super::writing();
    arrive(&mut writing, 0, 10, Class::Plain);
    let out = writing.handle(
        1,
        In::Switch {
            main: Some("other".to_string()),
        },
    );
    assert_eq!(dropped(&out), [(10, Why::Switched)]);
}

/// 请来的那一刻主线被后台的活占着；等主线空了，场上又有主人的一轮在说：说完才写。主人自己打的不等。
#[test]
fn an_invited_text_is_not_written_while_another_round_is_on_stage() {
    let mut writing = writing();
    post(&mut writing, 0, 9, Class::Named);
    writing.handle(1, ok(1));
    event(&mut writing, 2, MAIN, started(20, &[9]));
    tool(&mut writing, 3, MAIN, 20);
    assert!(post(&mut writing, 4, 10, Class::Paid).is_empty());
    // 主人说话：打断后台的那一件，主人的先写、先说。
    let out = writing.handle(
        5,
        In::Start {
            round: 1,
            reason: Reason::Addressed,
            lines: vec!["L1".to_string()],
            seqs: vec![30],
            direct: true,
        },
    );
    assert_eq!(respond(&out).map(|(_, _, to)| to), Some(vec![30]));
    writing.handle(6, ok(3));
    event(&mut writing, 7, MAIN, started(40, &[30]));
    say(&mut writing, 8, MAIN, 40, "主人的回答。");
    let out = event(&mut writing, 9, MAIN, ended(40));
    assert!(respond(&out).is_none(), "写完了还在说：{out:?}");
    // 这时主播自己打了一句：主线空着，当场写。
    let out = arrive(&mut writing, 10, 31, Class::Owner);
    assert_eq!(respond(&out).map(|(_, _, to)| to), Some(vec![31]));
    writing.handle(11, ok(4));
    event(&mut writing, 12, MAIN, started(50, &[31]));
    say(&mut writing, 13, MAIN, 50, "看到了。");
    assert!(respond(&event(&mut writing, 14, MAIN, ended(50))).is_none());
    let over = |round| In::Over {
        round,
        how: Over::Ended,
    };
    assert!(
        respond(&writing.handle(15, over(1))).is_none(),
        "主播那一句报好了，马上要说"
    );
    writing.handle(
        16,
        In::Start {
            round: 2,
            reason: Reason::Owner,
            lines: vec!["T31".to_string()],
            seqs: Vec::new(),
            direct: false,
        },
    );
    let out = writing.handle(17, over(2));
    assert_eq!(respond(&out).map(|(_, _, to)| to), Some(vec![10]));
}
