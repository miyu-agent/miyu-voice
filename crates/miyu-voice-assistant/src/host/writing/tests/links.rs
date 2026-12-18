//! 施工 LV-63：模型的回答只有链接（几行加粗的、列表的链接）：一句都念不出来，照「它选择不说」收尾（撤掉这个单位，推
//! `dropped`，原因 `silent`）；有一句话的照常报好。

use super::{MAIN, ended, event, post, say, started, writing};
use crate::host::writing::{Class, Do, In, Why, Writing};

/// 一条普通的文字（序号 10）在主线上开了轮（核心的第 20 轮）。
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

#[test]
fn a_reply_of_only_links_is_withdrawn_like_saying_nothing() {
    let mut writing = running();
    assert!(
        say(
            &mut writing,
            3,
            MAIN,
            20,
            "**[某某官网](https://example.com/zh)**\n"
        )
        .is_empty()
    );
    assert!(
        say(
            &mut writing,
            4,
            MAIN,
            20,
            "- [Docs](https://docs.example.com)\n"
        )
        .is_empty()
    );
    let out = event(&mut writing, 5, MAIN, ended(20));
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

/// 句子里夹着链接的照常报好（一句切出来要等后面又来了字）；链接的一行后面有一句话的，那一句切出来时报好。
#[test]
fn a_sentence_with_or_after_links_is_still_reported() {
    let mut writing = running();
    assert!(
        say(
            &mut writing,
            3,
            MAIN,
            20,
            "去[某某官网](https://example.com/zh)看看。"
        )
        .is_empty()
    );
    let out = say(&mut writing, 4, MAIN, 20, "还有");
    assert_eq!(
        out,
        [Do::Ready {
            id: "T10".to_string()
        }]
    );
    let mut writing = running();
    let links = "[甲站](https://example.com/a)、[乙站](https://example.org/b)\n";
    assert!(say(&mut writing, 3, MAIN, 20, links).is_empty());
    assert!(say(&mut writing, 4, MAIN, 20, "官网在上面。").is_empty());
    let out = say(&mut writing, 5, MAIN, 20, "还有");
    assert_eq!(
        out,
        [Do::Ready {
            id: "T10".to_string()
        }]
    );
}
