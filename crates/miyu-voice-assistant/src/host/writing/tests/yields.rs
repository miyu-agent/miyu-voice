//! 存字、报好、绑上、让出场、后续（S1～S9、J17、J18）：第一句报好；开轮时照先后交出存着的；进了工具调用就让出场（开了轮的
//! 收尾、没开轮的撤）；之后写出来的是后续，编号递增；让出场以后的批数、时长上限；主人直接说的不收；`busy` 不数让出场的。

use serde_json::json;
use voice_engine::{Clip, Thought};
use voice_floor::Reason;

use super::{MAIN, ended, event, post, say, started, text, tool, with, writing};
use crate::host::writing::{Class, Do, In, Limits, Why, Writing};

/// 第 1 件（序号 10，普通）在主线上跑着，核心那一轮是 20。
fn running() -> Writing {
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
    writing
}

fn start(writing: &mut Writing, now: u64, round: u64, id: &str) -> Vec<Do> {
    writing.handle(
        now,
        In::Start {
            round,
            reason: Reason::Plain,
            lines: vec![id.to_string()],
            seqs: vec![10],
            direct: false,
        },
    )
}

fn text_of(round: u64, text: &str) -> Do {
    Do::Think(Thought::Text {
        round,
        text: text.to_string(),
    })
}

#[test]
fn the_first_sentence_reports_the_unit_ready_and_half_a_sentence_does_not() {
    let mut writing = running();
    assert!(say(&mut writing, 3, MAIN, 20, "你好").is_empty());
    let out = say(&mut writing, 4, MAIN, 20, "。今天");
    assert_eq!(
        out,
        [Do::Ready {
            id: "T10".to_string()
        }]
    );
    assert!(
        say(&mut writing, 5, MAIN, 20, "天气不错。").is_empty(),
        "报过的不再报"
    );
}

#[test]
fn a_reply_that_is_only_an_aside_is_withdrawn_like_saying_nothing() {
    let mut writing = running();
    say(&mut writing, 3, MAIN, 20, "（不插话。）");
    let out = event(&mut writing, 4, MAIN, ended(20));
    assert_eq!(
        out,
        [
            Do::Withdraw {
                id: "T10".to_string()
            },
            Do::Dropped {
                seq: 10,
                why: Why::Silent
            }
        ]
    );
}

#[test]
fn a_bound_unit_gets_what_was_kept_in_order_then_the_rest_live() {
    let mut writing = running();
    say(&mut writing, 3, MAIN, 20, "你好");
    say(&mut writing, 4, MAIN, 20, "。今天");
    say(&mut writing, 5, MAIN, 20, "天气不错。");
    let out = start(&mut writing, 6, 5, "T10");
    assert_eq!(
        out,
        [
            Do::Think(Thought::Started { round: 5 }),
            text_of(5, "你好。今天天气不错。")
        ]
    );
    assert_eq!(
        say(&mut writing, 7, MAIN, 20, "再见。"),
        [text_of(5, "再见。")]
    );
    assert_eq!(
        event(&mut writing, 8, MAIN, ended(20)),
        [Do::Think(Thought::Ended { round: 5 })]
    );
}

#[test]
fn a_round_for_an_unknown_unit_ends_at_once() {
    let mut writing = running();
    assert_eq!(
        start(&mut writing, 3, 7, "T99"),
        [Do::Think(Thought::Ended { round: 7 })]
    );
}

#[test]
fn a_bound_unit_that_starts_a_tool_ends_its_round_and_later_text_is_a_follow_up() {
    let mut writing = running();
    say(&mut writing, 3, MAIN, 20, "我去点歌。好");
    start(&mut writing, 4, 5, "T10");
    let out = tool(&mut writing, 5, MAIN, 20);
    assert_eq!(
        out,
        [Do::Think(Thought::Ended { round: 5 })],
        "工具不交引擎"
    );
    let out = say(&mut writing, 6, MAIN, 20, "点好了。嗯");
    assert_eq!(
        out,
        [
            Do::Follow {
                id: "T10+1".to_string(),
                class: Class::Plain
            },
            Do::Ready {
                id: "T10+1".to_string()
            }
        ]
    );
    // 又一批工具、又写了：第二个后续。
    assert!(tool(&mut writing, 7, MAIN, 20).is_empty());
    let out = say(&mut writing, 8, MAIN, 20, "切好了。嗯");
    assert_eq!(
        out,
        [
            Do::Follow {
                id: "T10+2".to_string(),
                class: Class::Plain
            },
            Do::Ready {
                id: "T10+2".to_string()
            }
        ]
    );
    // 后续开了轮：存着的照先后交，已经收尾的（又进了工具）补 `Ended`。
    let out = start(&mut writing, 9, 6, "T10+1");
    assert_eq!(
        out,
        [
            Do::Think(Thought::Started { round: 6 }),
            text_of(6, "点好了。嗯"),
            Do::Think(Thought::Ended { round: 6 })
        ]
    );
}

#[test]
fn a_unit_that_starts_a_tool_before_its_first_sentence_is_withdrawn() {
    let mut writing = running();
    let out = tool(&mut writing, 3, MAIN, 20);
    assert_eq!(
        out,
        [Do::Withdraw {
            id: "T10".to_string()
        }]
    );
    assert!(writing.main_busy(), "它的轮照旧在主线上跑");
    let out = say(&mut writing, 4, MAIN, 20, "查到了。嗯");
    assert_eq!(
        out,
        [
            Do::Follow {
                id: "T10+1".to_string(),
                class: Class::Plain
            },
            Do::Ready {
                id: "T10+1".to_string()
            }
        ]
    );
}

#[test]
fn a_reported_unit_that_starts_a_tool_plays_what_it_has_and_then_ends() {
    let mut writing = running();
    say(&mut writing, 3, MAIN, 20, "稍等。我");
    assert!(tool(&mut writing, 4, MAIN, 20).is_empty());
    let out = start(&mut writing, 5, 5, "T10");
    assert_eq!(
        out,
        [
            Do::Think(Thought::Started { round: 5 }),
            text_of(5, "稍等。我"),
            Do::Think(Thought::Ended { round: 5 })
        ]
    );
}

/// 施工 LV-60 丙：上限从 40 批改成 12 批（只有一条主线，它占着就挡着所有人）；2026-12-18 项目主人改成 24 批：让出场以后
/// 第 25 批收住。
#[test]
fn after_yielding_more_than_24_tool_batches_cancels_but_not_a_direct_round() {
    let mut writing = running();
    tool(&mut writing, 3, MAIN, 20);
    for step in 0..24 {
        let out = tool(&mut writing, 4 + step, MAIN, 20);
        assert!(out.is_empty(), "step {step}: {out:?}");
    }
    let out = tool(&mut writing, 100, MAIN, 20);
    assert_eq!(
        out,
        [
            Do::Interrupt {
                session: MAIN.to_string()
            },
            Do::Dropped {
                seq: 10,
                why: Why::Runaway
            }
        ]
    );
    // 主人直接说的：一百批也不收。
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
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 2, MAIN, started(40, &[30]));
    for step in 0..100 {
        let out = tool(&mut writing, 3 + step, MAIN, 40);
        assert!(
            !out.iter().any(|todo| matches!(todo, Do::Interrupt { .. })),
            "{out:?}"
        );
    }
}

/// 施工 LV-60 丙：上限从 180 秒改成 60 秒，2026-12-18 项目主人改成 120 秒；从让出场的那一刻算，不看之后最近一次动静（那是
/// 让出场以前的「多久没动静」，60 秒）。
#[test]
fn after_yielding_the_time_limit_applies_instead_of_the_idle_one() {
    let mut writing = running();
    tool(&mut writing, 1_000, MAIN, 20);
    tool(&mut writing, 50_000, MAIN, 20);
    assert!(writing.handle(120_999, In::Tick).is_empty());
    let out = writing.handle(121_000, In::Tick);
    assert_eq!(
        out,
        [
            Do::Interrupt {
                session: MAIN.to_string()
            },
            Do::Dropped {
                seq: 10,
                why: Why::Timeout
            }
        ]
    );
    // 主人直接说的：让出场以后跑多久都不收。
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
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 2, MAIN, started(40, &[30]));
    tool(&mut writing, 1_000, MAIN, 40);
    assert!(writing.handle(600_000, In::Tick).is_empty());
}

#[test]
fn busy_does_not_count_a_yielded_unit_with_nothing_to_play() {
    let mut writing = running();
    for seq in 11..=17 {
        post(&mut writing, 3, seq, Class::Plain);
    }
    assert_eq!(writing.unfinished(), 8);
    tool(&mut writing, 4, MAIN, 20);
    assert_eq!(writing.unfinished(), 7, "让出场、手里没有待播的不算");
    assert!(writing.text(5, text(18, Class::Plain)).is_ok());
    // 让出场以后又写出一句（后续报好了）：又算上。
    say(&mut writing, 6, MAIN, 20, "好了。嗯");
    // 施工 LV-70：第 18 条场控还没请写，不算（原来一交来就算，是 9）。
    assert_eq!(writing.unfinished(), 8);
}

#[test]
fn a_voice_counts_as_a_whole_sentence_and_is_fetched_first() {
    let mut writing = running();
    let out = event(
        &mut writing,
        3,
        MAIN,
        json!({"kind": "tool.result", "turn": 20,
               "body": {"call_id": "c1", "sent": [{"blob": "b1", "voice": true}]}}),
    );
    assert!(
        out.contains(&Do::Fetch {
            job: 1,
            session: MAIN.to_string(),
            blob: "b1".to_string(),
            text: String::new()
        }),
        "{out:?}"
    );
    let clip = Clip {
        audio: vec![1, 2],
        duration: 800,
    };
    let out = writing.handle(
        4,
        In::Voice {
            job: 1,
            text: "念一句".to_string(),
            clip: clip.clone(),
        },
    );
    assert_eq!(
        out,
        [Do::Ready {
            id: "T10".to_string()
        }]
    );
    let out = start(&mut writing, 5, 5, "T10");
    assert_eq!(
        out,
        [
            Do::Think(Thought::Started { round: 5 }),
            Do::Voice {
                round: 5,
                text: "念一句".to_string(),
                clip: clip.clone()
            }
        ]
    );
    let out = writing.handle(
        6,
        In::Voice {
            job: 1,
            text: "再念".to_string(),
            clip: clip.clone(),
        },
    );
    assert_eq!(
        out,
        [Do::Voice {
            round: 5,
            text: "再念".to_string(),
            clip
        }]
    );
}

#[test]
fn the_limits_can_be_changed() {
    let limits = Limits {
        steps_after_yield: 1,
        ..Limits::default()
    };
    let mut writing = with(limits);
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
    tool(&mut writing, 3, MAIN, 20);
    assert!(tool(&mut writing, 4, MAIN, 20).is_empty());
    let out = tool(&mut writing, 5, MAIN, 20);
    assert!(
        out.contains(&Do::Dropped {
            seq: 10,
            why: Why::Runaway
        }),
        "{out:?}"
    );
}

#[test]
fn follow_ups_take_the_class_of_their_job() {
    // 付费的文字的后续照付费（场控那边不再查致谢）。
    let mut writing = super::writing();
    post(&mut writing, 0, 10, Class::Paid);
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 2, MAIN, started(20, &[10]));
    tool(&mut writing, 3, MAIN, 20);
    let out = say(&mut writing, 4, MAIN, 20, "谢谢。嗯");
    assert_eq!(
        out[0],
        Do::Follow {
            id: "T10+1".to_string(),
            class: Class::Paid
        }
    );
    // 主人说的轮的后续是「主人」，不确定、安静太久的照点名，补谢的照付费。
    for (reason, class) in [
        (Reason::Addressed, Class::Owner),
        (Reason::Unsure, Class::Named),
        (Reason::Silence, Class::Named),
        (Reason::Thanks, Class::Paid),
    ] {
        let mut writing = super::writing();
        writing.handle(
            0,
            In::Start {
                round: 3,
                reason,
                lines: Vec::new(),
                seqs: Vec::new(),
                direct: false,
            },
        );
        // 只带事实的一轮照开轮回应的 `events` 认（施工 LV-43）。
        writing.handle(
            1,
            In::Responded {
                job: 1,
                ok: true,
                events: vec![39, 40],
            },
        );
        event(&mut writing, 2, MAIN, super::started_by(40, 39));
        tool(&mut writing, 3, MAIN, 40);
        let out = say(&mut writing, 4, MAIN, 40, "好了。嗯");
        assert_eq!(
            out[0],
            Do::Follow {
                id: "R3+1".to_string(),
                class
            },
            "{reason:?}"
        );
    }
}
