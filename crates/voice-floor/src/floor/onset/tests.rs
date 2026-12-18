//! 施工 LV-62 验收第 1 条：人一开口就停下，短的一声以后从这一句的开头接着说，攒够 `cut_after` 留着；同一句只因为短的一声
//! 重来一次。

use crate::floor::stage::{Stage, judged, sentence, to_ai};
use crate::{Action, Event, State, To, What, Why};

/// AI 在回甲的话：两句，第 1 句 4 秒、第 2 句 2 秒，后端说完了。交回舞台和第一句开播的时间。
fn speaking(seed: u64) -> (Stage, u64) {
    let mut stage = Stage::new(seed).player();
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, to_ai("l1", 1_000));
    stage.at(1_150, sentence(1, 1, 4_000));
    stage.at(1_160, sentence(1, 2, 2_000));
    stage.at(1_170, Event::RoundEnded { round: 1 });
    stage.until(1_700);
    let first = stage.plays()[0].0;
    (stage, first)
}

fn ids(stage: &Stage) -> Vec<u64> {
    stage.plays().iter().map(|(_, id)| *id).collect()
}

fn holds(stage: &Stage) -> Vec<(u64, Action)> {
    stage.find(|action| matches!(action, Action::Hold { .. }))
}

fn ducks(stage: &Stage) -> Vec<(u64, Action)> {
    stage.find(|action| matches!(action, Action::Duck | Action::Unduck))
}

fn parks(stage: &Stage) -> Vec<(u64, Action)> {
    stage.find(|action| matches!(action, Action::Park { .. }))
}

fn interrupts(stage: &Stage) -> Vec<(u64, Action)> {
    stage.find(|action| matches!(action, Action::Interrupt { .. } | Action::Stop))
}

/// 第 1 句播了 1 秒（还剩 3 秒）时有人开口：同一时刻交 `Hold`，不压低；记一笔「开口」。
#[test]
fn an_onset_with_3_seconds_left_holds_at_once_without_ducking() {
    let (mut stage, first) = speaking(1);
    let onset = first + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    assert_eq!(holds(&stage), [(onset, Action::Hold { id: 1 })]);
    assert!(ducks(&stage).is_empty(), "不压低");
    assert!(
        stage
            .notes()
            .iter()
            .any(|(at, note)| *at == onset && note.what == What::Hold(1) && note.why == Why::Onset)
    );
    assert!(parks(&stage).is_empty(), "这一轮还是正在跑的一轮，先不留着");
    assert_eq!(stage.floor.held().parked, 0);
    assert_eq!(stage.floor.state(), State::Human);
}

/// 人声 0.5 秒就结束：结束以后 300 毫秒从头重播第 1 句；这一轮没有留着、没有被打断，第 2 句照常接着播，这一轮正常结束。
#[test]
fn a_half_second_voice_replays_the_sentence_300_ms_after_it_ends() {
    let (mut stage, first) = speaking(2);
    let onset = first + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    let quiet = onset + 500;
    stage.at(quiet, Event::Quiet { at: quiet });
    stage.until(quiet + 299);
    assert_eq!(ids(&stage), [1], "300 毫秒以内不重播");
    stage.until(quiet + 300);
    assert_eq!(stage.plays()[1], (quiet + 300, 1), "从头重播同一句");
    stage.until(quiet + 20_000);
    assert_eq!(
        stage.plays(),
        [(first, 1), (quiet + 300, 1), (quiet + 4_300, 2)]
    );
    assert!(parks(&stage).is_empty());
    assert!(interrupts(&stage).is_empty());
    assert!(
        stage
            .find(|action| matches!(action, Action::Resume { .. }))
            .is_empty()
    );
    assert!(ducks(&stage).is_empty());
    assert!(stage.noted(What::Finish(1)));
    assert_eq!(stage.floor.state(), State::Quiet);
}

/// 人声攒够 0.8 秒：交 `Park`，没有第二次 `Hold`；人说完、那句话的判断到了以后 `Resume`，从第 1 句的开头播。
#[test]
fn a_voice_that_adds_up_to_800_ms_parks_without_a_second_hold() {
    let (mut stage, first) = speaking(3);
    let onset = first + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    stage.until(onset + 799);
    assert!(parks(&stage).is_empty());
    stage.until(onset + 800);
    assert_eq!(parks(&stage), [(onset + 800, Action::Park { round: 1 })]);
    assert_eq!(holds(&stage), [(onset, Action::Hold { id: 1 })], "只停一次");
    assert!(stage.notes().iter().any(|(at, note)| *at == onset + 800
        && note.what == What::Park(1)
        && note.why == Why::Persisted
        && note.waited == 800));
    let quiet = onset + 2_000;
    stage.at(quiet, Event::Quiet { at: quiet });
    stage.until(quiet + 1_000);
    assert_eq!(ids(&stage), [1], "人说完了、判断没到：不重播");
    stage.at(quiet + 1_000, judged("l2", To::Other, quiet));
    stage.until(quiet + 20_000);
    let resumes = stage.find(|action| matches!(action, Action::Resume { .. }));
    assert_eq!(resumes.len(), 1);
    assert!(resumes[0].0 >= quiet + 1_000);
    let plays = stage.plays();
    assert_eq!(ids(&stage), [1, 1, 2]);
    assert!(plays[1].0 >= resumes[0].0);
    assert!(interrupts(&stage).is_empty());
    assert!(stage.noted(What::Finish(1)));
}

/// 不确定是对谁说的那一轮（原因不能留着）正在播时有人开口：照旧压低，攒够 800 毫秒停下、打断。
#[test]
fn an_unsure_round_still_ducks_and_is_cut_after_800_ms() {
    let mut stage = Stage::new(8).player();
    stage.at(0, Event::Onset { at: 0 });
    stage.at(1_000, Event::Quiet { at: 1_000 });
    stage.at(1_100, judged("l1", To::Unsure, 1_000));
    stage.until(3_000);
    stage.at(3_010, sentence(1, 1, 3_000));
    stage.until(3_100);
    stage.at(4_000, Event::Onset { at: 4_000 });
    assert_eq!(ducks(&stage), [(4_000, Action::Duck)]);
    assert!(holds(&stage).is_empty());
    stage.until(4_799);
    assert!(interrupts(&stage).is_empty());
    stage.until(4_800);
    let cut: Vec<u64> = interrupts(&stage).iter().map(|(at, _)| *at).collect();
    assert_eq!(cut, [4_800, 4_800], "停下、打断");
    assert!(holds(&stage).is_empty());
    assert!(parks(&stage).is_empty());
}

/// 丙：第 1 句被短的一声停过一次、重播时又来短的一声：这一次只压低、不停，播完接着第 2 句。
#[test]
fn a_replayed_sentence_only_ducks_for_a_second_blip() {
    let (mut stage, first) = speaking(4);
    let onset = first + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    stage.at(onset + 500, Event::Quiet { at: onset + 500 });
    stage.until(onset + 800);
    let replay = stage.plays()[1].0;
    assert_eq!(replay, onset + 800);
    let again = replay + 1_000;
    stage.at(again, Event::Onset { at: again });
    stage.at(again + 500, Event::Quiet { at: again + 500 });
    stage.until(again + 20_000);
    assert_eq!(holds(&stage), [(onset, Action::Hold { id: 1 })]);
    assert_eq!(
        ducks(&stage),
        [(again, Action::Duck), (again + 500, Action::Unduck)]
    );
    assert_eq!(
        stage.plays(),
        [(first, 1), (replay, 1), (replay + 4_000, 2)],
        "重播的那一次播完"
    );
    assert!(parks(&stage).is_empty());
}

/// 丙：重播时来的是攒够 0.8 秒的人声：照老办法压低、攒够了停下（`Hold`，原因是攒够）、留着；接着说时从头再播。
#[test]
fn a_replayed_sentence_is_held_and_parked_by_a_long_voice() {
    let (mut stage, first) = speaking(5);
    let onset = first + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    stage.at(onset + 500, Event::Quiet { at: onset + 500 });
    stage.until(onset + 800);
    let replay = stage.plays()[1].0;
    let again = replay + 1_000;
    stage.at(again, Event::Onset { at: again });
    assert_eq!(ducks(&stage), [(again, Action::Duck)]);
    stage.until(again + 800);
    assert_eq!(
        holds(&stage),
        [
            (onset, Action::Hold { id: 1 }),
            (again + 800, Action::Hold { id: 1 })
        ]
    );
    assert!(stage.notes().iter().any(|(at, note)| *at == again + 800
        && note.what == What::Hold(1)
        && note.why == Why::Persisted));
    assert_eq!(parks(&stage), [(again + 800, Action::Park { round: 1 })]);
    let quiet = again + 2_000;
    stage.at(quiet, Event::Quiet { at: quiet });
    stage.until(quiet + 20_000);
    assert_eq!(ids(&stage), [1, 1, 1, 2]);
    // 留着以后接着说的那一次不受「只重来一次」管：再有人开口照样马上停。
    let (mut stage, first) = speaking(5);
    let onset = first + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    stage.at(onset + 500, Event::Quiet { at: onset + 500 });
    stage.until(onset + 800);
    let again = onset + 1_800;
    stage.at(again, Event::Onset { at: again });
    stage.until(again + 800);
    stage.at(again + 1_000, Event::Quiet { at: again + 1_000 });
    stage.until(again + 4_000);
    let resumed = stage.plays()[2].0;
    stage.at(resumed + 500, Event::Onset { at: resumed + 500 });
    assert_eq!(
        holds(&stage).last(),
        Some(&(resumed + 500, Action::Hold { id: 1 }))
    );
}

/// 开口停下以后的 300 毫秒里又开口：不重播，重新算；第二次也是短的一声，就从它结束以后 300 毫秒重播；第二次攒够了就留着。
#[test]
fn another_onset_within_300_ms_starts_over() {
    let (mut stage, first) = speaking(6);
    let onset = first + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    let quiet = onset + 500;
    stage.at(quiet, Event::Quiet { at: quiet });
    let again = quiet + 200;
    stage.at(again, Event::Onset { at: again });
    stage.until(quiet + 300);
    assert_eq!(ids(&stage), [1], "又开口了：不重播");
    stage.at(again + 400, Event::Quiet { at: again + 400 });
    stage.until(again + 699);
    assert_eq!(ids(&stage), [1]);
    stage.until(again + 700);
    assert_eq!(stage.plays()[1], (again + 700, 1));
    assert_eq!(holds(&stage).len(), 1);
    assert!(parks(&stage).is_empty());
    // 第二次攒够了 800 毫秒：留着，不再停。
    let (mut stage, first) = speaking(6);
    let onset = first + 1_000;
    stage.at(onset, Event::Onset { at: onset });
    stage.at(onset + 500, Event::Quiet { at: onset + 500 });
    let again = onset + 700;
    stage.at(again, Event::Onset { at: again });
    stage.until(again + 800);
    assert_eq!(parks(&stage), [(again + 800, Action::Park { round: 1 })]);
    assert_eq!(holds(&stage).len(), 1);
    assert_eq!(ids(&stage), [1]);
}

/// 听的消息晚到（施工 LV-6）：开口的消息一到就停；重播从人声真实结束的时刻算 300 毫秒，结束的消息到得比那还晚的，一到就重播。
#[test]
fn the_replay_counts_from_the_real_end_of_the_voice() {
    let (mut stage, first) = speaking(7);
    let onset = first + 1_000;
    stage.at(onset + 300, Event::Onset { at: onset });
    assert_eq!(holds(&stage), [(onset + 300, Action::Hold { id: 1 })]);
    stage.at(onset + 500, Event::Quiet { at: onset + 400 });
    stage.until(onset + 699);
    assert_eq!(ids(&stage), [1]);
    stage.until(onset + 700);
    assert_eq!(stage.plays()[1], (onset + 700, 1));
    // 结束的消息在真实结束以后 600 毫秒才到（停顿的消息先到，攒的人声停在 400 毫秒）：一到就重播。
    let (mut stage, first) = speaking(7);
    let onset = first + 1_000;
    stage.at(onset + 300, Event::Onset { at: onset });
    stage.at(onset + 600, Event::Pause { at: onset + 400 });
    stage.at(onset + 1_000, Event::Quiet { at: onset + 400 });
    assert!(parks(&stage).is_empty());
    assert_eq!(stage.plays()[1], (onset + 1_000, 1));
}
