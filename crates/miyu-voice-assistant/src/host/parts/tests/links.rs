//! 施工 LV-63 验收第 2 条：对话引擎接上宿主真用的「念得出来」（[`super::speakable`]），回答末尾另起几行的链接不交给合成、
//! 不交给场控、不上字幕；整轮只有链接的照「一句都念不出来」收尾；句子里夹着链接的照旧念链接的文字。

use std::sync::{Arc, Mutex};

use voice_engine::{
    Brain, Clip, EngineConfig, Entry, Heard, Heart, Job, Line, Log, Mouth, Msg, Played, RoundState,
    Spoken, Thought,
};
use voice_floor::{Kind, Start, Written};

use super::speakable;

/// 开过的轮的编号。
struct Rounds(Arc<Mutex<Vec<u64>>>);
impl Brain for Rounds {
    fn record(&mut self, _line: &Line) -> String {
        "L1".to_string()
    }
    fn start(&mut self, start: &Start) {
        self.0.lock().unwrap().push(start.round);
    }
    fn merge(&mut self, _round: u64, _lines: &[String], _quiet: bool) {}
    fn interrupt(&mut self, _round: u64, _heard: &Heard) {}
    fn cancel(&mut self, _round: u64) {}
    fn unsaid(&mut self, _round: u64, _texts: &[String]) {}
}

struct Quiet;
impl Mouth for Quiet {
    fn play(&self, _clip: &Clip) -> Played {
        Played::Finished
    }
    fn set_volume(&self, _volume: f32) {}
    fn stop(&self) {}
    fn position(&self) -> Option<u64> {
        None
    }
}

struct Entries(Arc<Mutex<Vec<Entry>>>);
impl Log for Entries {
    fn record(&mut self, entry: &Entry) {
        self.0.lock().unwrap().push(entry.clone());
    }
}

/// 一条普通的文字开一轮，模型写了 `reply`：合成的都交回（每句 1 秒），嘴照常播完。交回交给合成的字、播了几句、记录。
fn answer(reply: &str) -> (Vec<String>, usize, Vec<Entry>) {
    let rounds = Arc::new(Mutex::new(Vec::new()));
    let entries = Arc::new(Mutex::new(Vec::new()));
    let mut config = EngineConfig::default();
    // 来了就请写（施工 LV-70 的 `give_way`，默认 4 秒）：这里只看念不念。
    config.floor.give_way = 0;
    let mut heart = Heart::new(
        config,
        Box::new(Rounds(Arc::clone(&rounds))),
        Arc::new(Quiet),
        Box::new(Entries(Arc::clone(&entries))),
        Box::new(speakable),
    );
    let mut jobs = Vec::new();
    let written = Written {
        id: "T1".to_string(),
        from: "观众".to_string(),
        text: "有官网吗".to_string(),
        kind: Kind::Plain,
    };
    jobs.extend(heart.step(0, Msg::Written(written)));
    jobs.extend(heart.step(
        0,
        Msg::Ready {
            id: "T1".to_string(),
        },
    ));
    let round = *rounds.lock().unwrap().first().expect("a round started");
    for thought in [
        Thought::Started { round },
        Thought::Text {
            round,
            text: reply.to_string(),
        },
        Thought::Ended { round },
    ] {
        jobs.extend(heart.step(10, Msg::Brain(thought)));
    }
    let mut synthesized = Vec::new();
    let mut plays = 0;
    let mut now = 100;
    while let Some(job) = (!jobs.is_empty()).then(|| jobs.remove(0)) {
        match job {
            Job::Synthesize { round, id, text } => {
                synthesized.push(text);
                let clip = Clip {
                    audio: vec![1, 2, 3],
                    duration: 1_000,
                };
                jobs.extend(heart.step(
                    now,
                    Msg::Synthesized {
                        round,
                        id,
                        result: Ok(clip),
                    },
                ));
            }
            Job::Play { id, clip, .. } => {
                plays += 1;
                jobs.extend(heart.step(now, Msg::Mouth(Spoken::Started { id })));
                now += clip.duration;
                jobs.extend(heart.step(now, Msg::Mouth(Spoken::Ended { id })));
            }
            _ => {}
        }
    }
    // 到点的事推到 30 秒（再往后是「安静了很久」自己开口的轮，和这里无关）。
    while let Some(due) = heart.deadline().filter(|due| *due <= 30_000) {
        jobs.extend(heart.step(due, Msg::Tick));
    }
    assert!(jobs.is_empty(), "{jobs:?}");
    let entries = entries.lock().unwrap().clone();
    (synthesized, plays, entries)
}

/// 字幕（开始播的那几句的字）。
fn captions(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Saying { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// 第 1 轮（那条文字开的）怎么收尾的。
fn ended_as(entries: &[Entry]) -> Vec<RoundState> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Round { round: 1, state } if *state != RoundState::Started => Some(*state),
            _ => None,
        })
        .collect()
}

#[test]
fn link_lines_after_a_sentence_are_not_spoken() {
    let (synthesized, plays, entries) = answer(
        "有的，官网在下面。\n\n**[某某官网](https://example.com/zh)**\n**[某某文档](https://example.org/docs)**",
    );
    assert_eq!(synthesized, ["有的，官网在下面。"], "合成只调了一次");
    assert_eq!(plays, 1, "交给场控、播出去的只有那一句");
    assert_eq!(captions(&entries), ["有的，官网在下面。"]);
    assert_eq!(
        entries
            .iter()
            .filter(|entry| matches!(entry, Entry::Unspeakable { .. }))
            .count(),
        2
    );
    assert_eq!(ended_as(&entries), [RoundState::Ended]);
}

#[test]
fn a_reply_of_only_links_has_nothing_to_say() {
    let (synthesized, plays, entries) =
        answer("- [某某官网](https://example.com/zh)\n- [Docs](https://docs.example.com)");
    assert!(synthesized.is_empty(), "{synthesized:?}");
    assert_eq!(plays, 0);
    assert!(captions(&entries).is_empty());
    assert_eq!(ended_as(&entries), [RoundState::Silent], "它选择不说");
}

#[test]
fn a_link_inside_a_sentence_is_still_read() {
    let (synthesized, plays, entries) = answer("去[某某官网](https://example.com/zh)看看。");
    assert_eq!(synthesized.len(), 1, "{synthesized:?}");
    assert!(
        synthesized[0].contains("某某官网") && !synthesized[0].contains("example"),
        "{synthesized:?}"
    );
    assert_eq!(plays, 1);
    let captions = captions(&entries);
    assert_eq!(captions.len(), 1);
    assert!(captions[0].contains("某某官网"), "{captions:?}");
}

/// 施工 LV-72：来源写成「标题 ( 网址 )」的，和链接一样不念；整轮只有来源的一句都没有。
#[test]
fn titled_source_lines_are_not_spoken_either() {
    let (synthesized, plays, entries) = answer(
        "能玩，装补丁就行。\n\nAre We There Yet? ( https://example.com/?a=b )\nSome OS 18.2 Has Landed ( https://example.org/c )",
    );
    assert_eq!(synthesized, ["能玩，装补丁就行。"]);
    assert_eq!(plays, 1);
    assert_eq!(captions(&entries), ["能玩，装补丁就行。"]);
    assert_eq!(ended_as(&entries), [RoundState::Ended]);
    let (synthesized, _, entries) = answer("参考链接\n\nSome Title（https://example.com/a）");
    assert!(synthesized.is_empty(), "{synthesized:?}");
    assert_eq!(ended_as(&entries), [RoundState::Silent]);
}
