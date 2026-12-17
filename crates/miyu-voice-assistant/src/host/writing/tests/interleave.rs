//! 施工 LV-43：两条线的推送交错到（主线的一轮在写，支线的一轮也在写、结束），句子各进各的段，不交错进同一段。

use super::{MAIN, ended, event, open_lane, post, say, started, writing};
use crate::host::writing::{Class, Do, In};
use voice_engine::Thought;
use voice_floor::Reason;

#[test]
fn sentences_from_two_lines_arriving_interleaved_stay_in_their_own_units() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    post(&mut writing, 1, 11, Class::Plain);
    writing.handle(
        2,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    open_lane(&mut writing, 3, 2, "lane2", 20, 100);
    writing.handle(
        4,
        In::Responded {
            job: 2,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 5, MAIN, started(30, &[10]));
    event(&mut writing, 5, "lane2", started(40, &[11]));
    // 交错：主线半句、支线一整句、主线的另一半、支线结束、主线又一句。
    let mut out = say(&mut writing, 6, MAIN, 30, "主线的前");
    out.extend(say(&mut writing, 7, "lane2", 40, "支线这一句。完"));
    out.extend(say(&mut writing, 8, MAIN, 30, "半句。接着"));
    out.extend(event(&mut writing, 9, "lane2", ended(40)));
    out.extend(say(&mut writing, 10, MAIN, 30, "主线第二句。"));
    let ready: Vec<&Do> = out
        .iter()
        .filter(|todo| matches!(todo, Do::Ready { .. }))
        .collect();
    assert_eq!(
        ready,
        [
            &Do::Ready {
                id: "T11".to_string()
            },
            &Do::Ready {
                id: "T10".to_string()
            }
        ]
    );
    let bind = |writing: &mut crate::host::writing::Writing, round: u64, id: &str| {
        writing.handle(
            11,
            In::Start {
                round,
                reason: Reason::Plain,
                lines: vec![id.to_string()],
                seqs: Vec::new(),
                direct: false,
            },
        )
    };
    let lane = bind(&mut writing, 1, "T11");
    assert_eq!(
        lane,
        [
            Do::Think(Thought::Started { round: 1 }),
            Do::Think(Thought::Text {
                round: 1,
                text: "支线这一句。完".to_string()
            }),
            Do::Think(Thought::Ended { round: 1 })
        ]
    );
    let main = bind(&mut writing, 2, "T10");
    assert_eq!(
        main,
        [
            Do::Think(Thought::Started { round: 2 }),
            Do::Think(Thought::Text {
                round: 2,
                text: "主线的前半句。接着主线第二句。".to_string()
            })
        ]
    );
}
