//! 「让它停」和换场景（J20、J21、J1 的「让它停以后 30 秒」）：在写的全部取消（在后台跑的也是），支线退订，主线上写好了没开轮
//! 的记「没说出来」；「让它停」以后 30 秒里不付费的文字回 `busy`，换场景不设。

use super::{MAIN, event, open_lane, post, say, started, text, tool, writing};
use crate::host::writing::{Class, Do, Fact, In, Refused, Why, Writing};

/// 第 1 件（序号 10）在主线上跑，写好了一句、报好了还没开轮；第 2 件（序号 11）在支线 `lane2` 上跑、已经让出场（后台）；
/// 第 3 件（序号 12）在分叉。
fn three() -> Writing {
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
    say(&mut writing, 3, MAIN, 20, "写好了。没");
    post(&mut writing, 4, 11, Class::Plain);
    open_lane(&mut writing, 5, 2, "lane2", 20, 100);
    writing.handle(
        6,
        In::Responded {
            job: 2,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 7, "lane2", started(30, &[11]));
    tool(&mut writing, 8, "lane2", 30);
    post(&mut writing, 9, 12, Class::Named);
    writing
}

#[test]
fn hush_cancels_everything_being_written_including_in_the_background() {
    let mut writing = three();
    let out = writing.handle(10, In::Hush);
    for todo in [
        Do::Interrupt {
            session: MAIN.to_string(),
        },
        Do::Interrupt {
            session: "lane2".to_string(),
        },
        Do::Dropped {
            seq: 10,
            why: Why::Stopped,
        },
        Do::Dropped {
            seq: 11,
            why: Why::Stopped,
        },
        Do::Dropped {
            seq: 12,
            why: Why::Stopped,
        },
        Do::Unsubscribe {
            session: "lane2".to_string(),
        },
        Do::Note(Fact::Unsaid(vec!["写好了。没".to_string()])),
    ] {
        assert!(out.contains(&todo), "missing {todo:?} in {out:?}");
    }
    assert_eq!(out.len(), 7, "{out:?}");
    assert!(!writing.main_busy());
    assert_eq!(writing.lanes_writing(), 0);
    // 打断的那几轮推来的结束对不上任何一件活。
    assert!(event(&mut writing, 11, MAIN, super::ended(20)).is_empty());
}

#[test]
fn after_hush_unpaid_text_is_busy_for_30_seconds_and_paid_text_is_taken() {
    let mut writing = three();
    writing.handle(10, In::Hush);
    assert_eq!(
        writing.text(30_009, text(13, Class::Plain)),
        Err(Refused::Busy)
    );
    assert_eq!(
        writing.text(30_009, text(13, Class::Named)),
        Err(Refused::Busy)
    );
    assert!(writing.text(30_009, text(14, Class::Paid)).is_ok());
    assert!(writing.text(30_010, text(15, Class::Plain)).is_ok());
}

#[test]
fn a_switch_drops_everything_without_notes_or_a_quiet_period() {
    let mut writing = three();
    let out = writing.handle(
        10,
        In::Switch {
            main: Some("main2".to_string()),
        },
    );
    assert!(
        out.contains(&Do::Dropped {
            seq: 10,
            why: Why::Switched
        }),
        "{out:?}"
    );
    assert!(out.contains(&Do::Unsubscribe {
        session: "lane2".to_string()
    }));
    assert!(
        !out.iter().any(|todo| matches!(todo, Do::Note(_))),
        "旧会话的事实不记到新的主线上"
    );
    let out = post(&mut writing, 11, 13, Class::Plain);
    assert_eq!(
        super::respond(&out),
        Some((4, "main2".to_string(), vec![13]))
    );
}
