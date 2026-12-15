//! 施工单 LV-6 第二节甲：停了一下、又接着说的事件和它们的先后（假的人声检测 `crate::fake`）。

use crate::fake::{FakeEmbedder, FakeVad, JIA, axis, join, samples, voice};
use crate::{Config, Event, Hearer, Roster};

/// 一块多长（`Config::hop`）：位置的误差不超过它。
const HOP: u64 = 512;

fn hearer_with(vad: FakeVad, config: Config) -> Hearer<FakeVad, FakeEmbedder> {
    let mut roster = Roster::new();
    assert!(roster.enroll("甲", &axis(JIA)));
    Hearer::new(vad, FakeEmbedder, config, roster)
}

/// 静 0.6 秒算说完、静 0.2 秒算停了一下的假检测器。
fn pausing() -> Hearer<FakeVad, FakeEmbedder> {
    hearer_with(FakeVad::with_hangover(0.6).pausing(0.2), Config::default())
}

/// 每次交 `chunk` 个采样，交完不收尾：交回 (报的时候的位置, 事件)，片段不要。
fn feed(
    hearer: &mut Hearer<FakeVad, FakeEmbedder>,
    audio: &[f32],
    chunk: usize,
) -> Vec<(u64, Event)> {
    let mut out = Vec::new();
    for part in audio.chunks(chunk.max(1)) {
        for event in hearer.feed(part) {
            out.push((hearer.position(), event));
        }
    }
    out.retain(|(_, event)| !matches!(event, Event::Piece(_)));
    out
}

/// 收尾，同样交回 (位置, 事件)；位置是收尾以后的（收尾把不够一块的那一截也算进去）。
fn finish(hearer: &mut Hearer<FakeVad, FakeEmbedder>) -> Vec<(u64, Event)> {
    let events = hearer.finish();
    let at = hearer.position();
    events
        .into_iter()
        .filter(|event| !matches!(event, Event::Piece(_)))
        .map(|event| (at, event))
        .collect()
}

/// 事件的名字（`O` 开口、`P` 停顿、`R` 接着说、`Q` 结束），方便比先后。
fn shape(events: &[(u64, Event)]) -> String {
    events
        .iter()
        .map(|(_, event)| match event {
            Event::Onset { .. } => 'O',
            Event::Pause { .. } => 'P',
            Event::Resume { .. } => 'R',
            Event::Quiet { .. } => 'Q',
            Event::Piece(_) => '.',
        })
        .collect()
}

fn at(event: &Event) -> u64 {
    match event {
        Event::Onset { at } | Event::Pause { at } | Event::Resume { at } | Event::Quiet { at } => {
            *at
        }
        Event::Piece(piece) => piece.end,
    }
}

/// 照施工单的先后保证查一串事件：每个区间是「O (P R)* P? Q」或者没有 O 的「Q」；同一个区间里 `at` 不倒退；
/// 每个 `at` 不大于报它时的位置。
fn check(events: &[(u64, Event)]) {
    let mut told = false;
    let mut paused = false;
    let mut last = 0;
    for (position, event) in events {
        let here = at(event);
        assert!(
            here <= *position,
            "{event:?} reported at {position}: {events:?}"
        );
        match event {
            Event::Onset { .. } => {
                assert!(!told, "a second onset: {events:?}");
                (told, paused, last) = (true, false, here);
                continue;
            }
            Event::Pause { .. } => {
                assert!(told && !paused, "pause out of order: {events:?}");
                paused = true;
            }
            Event::Resume { .. } => {
                assert!(told && paused, "resume out of order: {events:?}");
                paused = false;
            }
            Event::Quiet { .. } => {
                if told {
                    assert!(here >= last, "quiet before the last event: {events:?}");
                }
                (told, paused, last) = (false, false, 0);
                continue;
            }
            Event::Piece(_) => continue,
        }
        assert!(here >= last, "{event:?} goes back from {last}: {events:?}");
        last = here;
    }
}

fn near(actual: u64, seconds: f32) {
    let expected = u64::try_from(samples(seconds)).unwrap_or(0);
    assert!(
        actual.abs_diff(expected) <= HOP,
        "at {actual}, expected about {expected}"
    );
}

#[test]
fn a_short_stop_inside_a_talk_is_a_pause_and_a_resume_at_the_real_places() {
    // 0.5 秒静、甲 1 秒、停 0.3 秒、甲 1 秒、静 1 秒。
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 1.0),
        voice(0.0, 0.3),
        voice(JIA, 1.0),
        voice(0.0, 1.0),
    ]);
    let mut hearer = pausing();
    let events = feed(&mut hearer, &audio, 320);
    // 最后静下来的时候先停（0.2 秒）再结束（0.6 秒）：可以停在停顿上。
    assert_eq!(shape(&events), "OPRPQ", "{events:?}");
    check(&events);
    near(at(&events[0].1), 0.5);
    near(at(&events[1].1), 1.5);
    near(at(&events[2].1), 1.8);
    near(at(&events[3].1), 2.8);
    near(at(&events[4].1), 2.8);
    // 停顿在静了 0.2 秒时报，不等 0.6 秒。
    assert!(events[1].0 <= u64::try_from(samples(1.5 + 0.2)).unwrap_or(0) + HOP);
    // 停顿和结束的位置是同一处估法：最后一个停顿的 `at` 和结束的差不多。
    let mut tail = pausing();
    let ends = feed(
        &mut tail,
        &join(&[voice(0.0, 0.5), voice(JIA, 1.0), voice(0.0, 1.0)]),
        320,
    );
    assert_eq!(shape(&ends), "OPQ", "{ends:?}");
    assert!(at(&ends[1].1).abs_diff(at(&ends[2].1)) <= HOP, "{ends:?}");
}

#[test]
fn a_talk_shorter_than_the_onset_has_no_onset_and_no_pause() {
    // 甲 0.15 秒，静 0.05 秒就算停、静 0.1 秒算说完：停的时候还没到开口要的 0.3 秒，整个区间也不到。
    let audio = join(&[voice(0.0, 0.5), voice(JIA, 0.15), voice(0.0, 1.0)]);
    let mut hearer = hearer_with(FakeVad::with_hangover(0.1).pausing(0.05), Config::default());
    let events = feed(&mut hearer, &audio, 320);
    assert_eq!(shape(&events), "Q", "{events:?}");
    check(&events);
}

#[test]
fn already_stopped_when_the_onset_is_told_gives_a_pause_right_after_it() {
    // 甲只说 0.2 秒（不到开口要的 0.3 秒），静 0.02 秒就算停：还没报开口就已经停了，报开口的那一刻紧跟着报停顿，
    // 停顿的位置是真正停下的地方。
    let audio = join(&[voice(0.0, 0.5), voice(JIA, 0.2), voice(0.0, 1.0)]);
    let mut hearer = hearer_with(FakeVad::with_hangover(0.6).pausing(0.02), Config::default());
    let events = feed(&mut hearer, &audio, 320);
    assert_eq!(shape(&events), "OPQ", "{events:?}");
    assert_eq!(events[0].0, events[1].0, "the pause comes with the onset");
    check(&events);
    near(at(&events[1].1), 0.7);
}

#[test]
fn finishing_in_place_only_adds_quiet() {
    // 说着的时候收尾。
    let mut talking = pausing();
    let mut events = feed(
        &mut talking,
        &join(&[voice(0.0, 0.5), voice(JIA, 1.5)]),
        320,
    );
    events.extend(finish(&mut talking));
    assert_eq!(shape(&events), "OQ", "{events:?}");
    check(&events);
    // 停着的时候收尾：不补「接着说」。
    let mut paused = pausing();
    let mut events = feed(
        &mut paused,
        &join(&[voice(0.0, 0.5), voice(JIA, 1.0), voice(0.0, 0.4)]),
        320,
    );
    events.extend(finish(&mut paused));
    assert_eq!(shape(&events), "OPQ", "{events:?}");
    check(&events);
}

#[test]
fn a_talk_cut_at_the_longest_keeps_one_onset_and_the_pause_across_the_cut() {
    let config = Config {
        max_talk: samples(3.0),
        ..Config::default()
    };
    let mut hearer = hearer_with(FakeVad::with_hangover(0.6).pausing(0.2), config);
    // 2.8 秒、停 0.4 秒（停顿跨过 3 秒强制切开的地方）、再 2 秒。
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 2.8),
        voice(0.0, 0.4),
        voice(JIA, 2.0),
        voice(0.0, 1.0),
    ]);
    let all = {
        let mut out = Vec::new();
        for part in audio.chunks(320) {
            for event in hearer.feed(part) {
                out.push((hearer.position(), event));
            }
        }
        out
    };
    let pieces = all
        .iter()
        .filter(|(_, event)| matches!(event, Event::Piece(_)))
        .count();
    assert!(pieces >= 2, "the talk was cut: {all:?}");
    let events: Vec<(u64, Event)> = all
        .into_iter()
        .filter(|(_, event)| !matches!(event, Event::Piece(_)))
        .collect();
    assert_eq!(shape(&events), "OPRPQ", "{events:?}");
    check(&events);
    near(at(&events[1].1), 3.3);
    near(at(&events[2].1), 3.7);
}

#[test]
fn a_detector_that_disagrees_at_the_start_still_keeps_the_order() {
    // 照脚本：第二个检测器一开始就说「没有」，到 1.2 秒才说「有」，真实接上的地方在 1.0 秒（开口的检测器从 0.5 秒起就在说）。
    let vad = FakeVad::with_hangover(0.6).script(&[(0.0, false, 0.0), (1.2, true, 1.0)]);
    let mut hearer = hearer_with(vad, Config::default());
    let audio = join(&[voice(0.0, 0.5), voice(JIA, 1.5), voice(0.0, 1.0)]);
    let events = feed(&mut hearer, &audio, 320);
    assert_eq!(shape(&events), "OPRQ", "{events:?}");
    check(&events);
    // 停顿不早于开口；接着说扣掉滞后，在真实接上的地方。
    assert_eq!(at(&events[1].1), at(&events[0].1));
    near(at(&events[2].1), 1.0);
}

#[test]
fn places_estimated_out_of_order_are_clamped_so_they_never_go_back() {
    // 接着说估的位置（0.2 秒）比停顿（开口的地方）还早：不早于停顿。
    let vad = FakeVad::with_hangover(0.6).script(&[(0.0, false, 0.0), (1.2, true, 0.2)]);
    let mut hearer = hearer_with(vad, Config::default());
    let audio = join(&[voice(0.0, 0.5), voice(JIA, 1.5), voice(0.0, 1.0)]);
    let events = feed(&mut hearer, &audio, 320);
    assert_eq!(shape(&events), "OPRQ", "{events:?}");
    check(&events);
    assert_eq!(at(&events[2].1), at(&events[1].1));
    // 停顿估的位置（2.1 秒）比结束估的（2.0 秒）晚：结束不早于停顿。
    let vad = FakeVad::with_hangover(0.6).script(&[(2.15, false, 2.1)]);
    let mut hearer = hearer_with(vad, Config::default());
    let events = feed(&mut hearer, &audio, 320);
    assert_eq!(shape(&events), "OPQ", "{events:?}");
    check(&events);
    near(at(&events[1].1), 2.1);
    assert_eq!(at(&events[2].1), at(&events[1].1));
}

/// 只写了必须的几个方法的人声检测：三个新方法用默认的。
struct Plain(bool);

impl crate::Vad for Plain {
    fn accept(&mut self, _samples: &[f32]) {}
    fn speaking(&self) -> bool {
        self.0
    }
    fn lead(&self) -> usize {
        7
    }
    fn lag(&self) -> usize {
        9
    }
}

#[test]
fn the_defaults_follow_speaking_lag_and_lead() {
    use crate::Vad;
    for speaking in [true, false] {
        let vad = Plain(speaking);
        assert_eq!(vad.voiced(), speaking);
        assert_eq!((vad.pause_lag(), vad.resume_lead()), (9, 7));
    }
}

#[test]
fn many_stops_alternate_and_any_chunking_hears_the_same() {
    let mut parts = vec![voice(0.0, 0.5)];
    for _ in 0..5 {
        parts.push(voice(JIA, 0.6));
        parts.push(voice(0.0, 0.35));
    }
    parts.push(voice(0.0, 1.0));
    let audio = join(&parts);
    let by_sample = feed(&mut pausing(), &audio, 1);
    let by_second = feed(&mut pausing(), &audio, 16_000);
    assert_eq!(shape(&by_sample), "OPRPRPRPRPQ", "{by_sample:?}");
    check(&by_sample);
    let ats = |events: &[(u64, Event)]| events.iter().map(|(_, e)| e.clone()).collect::<Vec<_>>();
    assert_eq!(ats(&by_sample), ats(&by_second));
}

#[test]
fn without_a_pause_detector_nothing_new_is_reported() {
    // 默认的 `voiced` 跟着 `speaking`：0.3 秒的停顿留在区间里，不报停顿。
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 1.0),
        voice(0.0, 0.3),
        voice(JIA, 1.0),
        voice(0.0, 1.0),
    ]);
    let mut hearer = hearer_with(FakeVad::with_hangover(0.6), Config::default());
    let events = feed(&mut hearer, &audio, 320);
    assert_eq!(shape(&events), "OQ", "{events:?}");
}
