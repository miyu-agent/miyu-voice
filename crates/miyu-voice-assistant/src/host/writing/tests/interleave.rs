//! 施工 LV-43（LV-60 改成只有主线）：写比播超前，前一条那一轮结束、下一条在主线上接着写的时候，前一条写好的句子还没播；
//! 两条的句子各进各的段，不交错进同一段，场控开轮时各交各的。

use super::{MAIN, ended, event, post, say, started, writing};
use crate::host::writing::{Class, Do, In};
use voice_engine::Thought;
use voice_floor::Reason;

#[test]
fn sentences_from_two_turns_written_ahead_of_playback_stay_in_their_own_units() {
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
    event(&mut writing, 5, MAIN, started(30, &[10]));
    let mut out = say(&mut writing, 6, MAIN, 30, "主线的前");
    out.extend(say(&mut writing, 8, MAIN, 30, "半句。接着"));
    out.extend(say(&mut writing, 9, MAIN, 30, "主线第二句。"));
    out.extend(event(&mut writing, 10, MAIN, ended(30)));
    writing.handle(
        11,
        In::Responded {
            job: 2,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 12, MAIN, started(40, &[11]));
    out.extend(say(&mut writing, 13, MAIN, 40, "第二条这一句。完"));
    out.extend(event(&mut writing, 14, MAIN, ended(40)));
    let ready: Vec<&Do> = out
        .iter()
        .filter(|todo| matches!(todo, Do::Ready { .. }))
        .collect();
    assert_eq!(
        ready,
        [
            &Do::Ready {
                id: "T10".to_string()
            },
            &Do::Ready {
                id: "T11".to_string()
            }
        ]
    );
    let bind = |writing: &mut crate::host::writing::Writing, round: u64, id: &str| {
        writing.handle(
            15,
            In::Start {
                round,
                reason: Reason::Plain,
                lines: vec![id.to_string()],
                seqs: Vec::new(),
                direct: false,
            },
        )
    };
    let first = bind(&mut writing, 1, "T10");
    assert_eq!(
        first,
        [
            Do::Think(Thought::Started { round: 1 }),
            Do::Think(Thought::Text {
                round: 1,
                text: "主线的前半句。接着主线第二句。".to_string()
            }),
            Do::Think(Thought::Ended { round: 1 })
        ]
    );
    let second = bind(&mut writing, 2, "T11");
    assert_eq!(
        second,
        [
            Do::Think(Thought::Started { round: 2 }),
            Do::Think(Thought::Text {
                round: 2,
                text: "第二条这一句。完".to_string()
            }),
            Do::Think(Thought::Ended { round: 2 })
        ]
    );
}
