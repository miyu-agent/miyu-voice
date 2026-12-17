//! 引擎报一轮到头了（S10～S13、F1、J19）：支线上的把说出口的记回主线；被打断的、被收住的还在跑就打断它的会话（让出场的
//! 不打断）；主线上的事实攒着，主线空了再记；做完的活拿掉。

use voice_engine::{Heard, Thought};
use voice_floor::Reason;

use super::{MAIN, ended, event, post, say, started, tool, writing};
use crate::host::writing::{Class, Do, Fact, In, Over, Writing};

/// 主线被第 1 件（序号 10）占着；第 2 件（序号 25）在支线 `lane2` 上跑，核心那一轮是 103，写了一句、报好、场控开了轮 5。
fn on_lane() -> Writing {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    post(&mut writing, 1, 25, Class::Plain);
    writing.handle(
        2,
        In::Forked {
            job: 2,
            lane: "lane2".to_string(),
            upto: 20,
        },
    );
    writing.handle(3, In::Subscribed { job: 2, ok: true });
    writing.handle(
        4,
        In::Copied {
            job: 2,
            pairs: vec![(25, 102)],
        },
    );
    writing.handle(
        5,
        In::Responded {
            job: 2,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 6, "lane2", started(103, &[102]));
    say(&mut writing, 7, "lane2", 103, "你好。再见");
    bind(&mut writing, 8, "T25");
    writing
}

/// 第 1 件（序号 10）在主线上跑（核心的轮 20），写了一句、报好、场控开了轮 5。
fn on_main() -> Writing {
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
    event(&mut writing, 2, MAIN, started(20, &[10]));
    say(&mut writing, 3, MAIN, 20, "你好。再见");
    bind(&mut writing, 4, "T10");
    writing
}

fn bind(writing: &mut Writing, now: u64, id: &str) {
    let out = writing.handle(
        now,
        In::Start {
            round: 5,
            reason: Reason::Plain,
            lines: vec![id.to_string()],
            seqs: Vec::new(),
            direct: false,
        },
    );
    assert_eq!(out[0], Do::Think(Thought::Started { round: 5 }));
}

fn heard() -> Heard {
    Heard {
        done: vec!["你好。".to_string()],
        cut: Some("再".to_string()),
    }
}

#[test]
fn what_a_lane_said_goes_back_to_the_main_line_in_lines_of_at_most_1365() {
    let mut writing = on_lane();
    event(&mut writing, 9, "lane2", ended(103));
    let played = vec!["你好。".to_string(), "长".repeat(1_400)];
    let out = writing.handle(
        10,
        In::Over {
            round: 5,
            how: Over::Ended { played },
        },
    );
    let Some(Do::Deliver {
        line,
        turn,
        to,
        texts,
    }) = out.first()
    else {
        panic!("{out:?}");
    };
    assert_eq!(
        (line.as_str(), *turn, to.clone()),
        ("lane2", 103, vec!["live:u25".to_string()])
    );
    assert_eq!(
        texts
            .iter()
            .map(|text| text.chars().count())
            .collect::<Vec<_>>(),
        [3, 1_365, 35],
        "接上下一句会超的另起一行，一句本身超了的拆开"
    );
    assert_eq!(writing.unfinished(), 1, "做完了拿掉，只剩主线上那一件");
}

#[test]
fn an_interrupted_lane_unit_sends_back_what_was_heard_and_stops_its_turn() {
    let mut writing = on_lane();
    let out = writing.handle(
        9,
        In::Over {
            round: 5,
            how: Over::Interrupted { heard: heard() },
        },
    );
    assert_eq!(
        out,
        [
            Do::Interrupt {
                session: "lane2".to_string()
            },
            Do::Deliver {
                line: "lane2".to_string(),
                turn: 103,
                to: vec!["live:u25".to_string()],
                texts: vec!["你好。再".to_string()],
            }
        ]
    );
}

#[test]
fn an_interrupted_main_unit_stops_its_turn_and_notes_what_was_heard_once_the_main_line_is_free() {
    let mut writing = on_main();
    let out = writing.handle(
        5,
        In::Over {
            round: 5,
            how: Over::Interrupted { heard: heard() },
        },
    );
    assert_eq!(
        out,
        [Do::Interrupt {
            session: MAIN.to_string()
        }],
        "主线还忙：事实攒着"
    );
    assert!(say(&mut writing, 6, MAIN, 20, "打断以后又来的字。").is_empty());
    let out = event(&mut writing, 7, MAIN, ended(20));
    assert_eq!(out, [Do::Note(Fact::Interrupted(heard()))]);
}

#[test]
fn a_yielded_unit_is_not_stopped_when_what_it_played_is_interrupted() {
    let mut writing = on_main();
    tool(&mut writing, 5, MAIN, 20);
    let out = writing.handle(
        6,
        In::Over {
            round: 5,
            how: Over::Interrupted { heard: heard() },
        },
    );
    assert!(out.is_empty(), "在后台跑的不受打断影响：{out:?}");
    assert!(writing.main_busy());
}

#[test]
fn a_cancelled_unit_stops_its_turn_without_a_fact() {
    let mut writing = on_main();
    let played = vec!["你好。".to_string()];
    let out = writing.handle(
        5,
        In::Over {
            round: 5,
            how: Over::Cancelled { played },
        },
    );
    assert_eq!(
        out,
        [Do::Interrupt {
            session: MAIN.to_string()
        }]
    );
    assert!(event(&mut writing, 6, MAIN, ended(20)).is_empty());
}

#[test]
fn unsaid_sentences_are_noted_on_the_main_line_but_not_for_a_lane() {
    let mut writing = on_main();
    writing.handle(
        5,
        In::Unsaid {
            round: 5,
            texts: vec!["再见".to_string()],
        },
    );
    let out = event(&mut writing, 6, MAIN, ended(20));
    assert!(
        out.contains(&Do::Note(Fact::Unsaid(vec!["再见".to_string()]))),
        "{out:?}"
    );
    let mut writing = on_lane();
    let out = writing.handle(
        9,
        In::Unsaid {
            round: 5,
            texts: vec!["再见".to_string()],
        },
    );
    assert!(out.is_empty(), "{out:?}");
}
