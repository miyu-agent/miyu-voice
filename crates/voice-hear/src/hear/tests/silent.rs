//! 施工 LV-59 甲：一句话后面紧跟着整段的零（麦克风在说话当中被静音、门关着时交的零），交出来的片段里有没有整片是零的。
//!
//! 这一组照**现在**的切法断言（这一步不改切法）：试的几种里，只有「到了最长被强制切开的地方落在人声检测的拖尾里，紧跟着
//! 就地结束这一句（引擎的 `EndUtterance` 调 [`Hearer::finish`]）」切得出整片是零的片段；人声检测自己报说完的时候，结尾往回
//! 挪到静音开始的地方，夹在切点上，交不出东西。要不要改切法由主会话另定。

use crate::fake::{FakeEmbedder, FakeVad, JIA, YI, axis, join, samples, voice};
use crate::{Config, Event, Hearer, Piece, Roster};

/// 同 `voice_common::audio::SILENT_PEAK`（16 位里的 2）：`voice-hear` 不依赖 `voice-common`，这里照抄这个数。
const SILENT_PEAK: f32 = 2.0 / 32768.0;

fn all_zero(piece: &Piece) -> bool {
    piece.audio.iter().all(|sample| sample.abs() <= SILENT_PEAK)
}

fn hearer_with(vad: FakeVad, config: Config) -> Hearer<FakeVad, FakeEmbedder> {
    let mut roster = Roster::new();
    assert!(roster.enroll("甲", &axis(JIA)));
    assert!(roster.enroll("乙", &axis(YI)));
    Hearer::new(vad, FakeEmbedder, config, roster)
}

/// 每次交 320 个采样；`end_at`（秒）有的，交到那里就地结束这一句（同引擎收到 `EndUtterance`），再接着交剩下的。最后收尾。
fn cut(
    hearer: &mut Hearer<FakeVad, FakeEmbedder>,
    audio: &[f32],
    end_at: Option<f32>,
) -> Vec<Piece> {
    let split = end_at.map_or(audio.len(), |seconds| samples(seconds).min(audio.len()));
    let mut events = Vec::new();
    for part in audio[..split].chunks(320) {
        events.extend(hearer.feed(part));
    }
    if end_at.is_some() {
        events.extend(hearer.finish());
    }
    for part in audio[split..].chunks(320) {
        events.extend(hearer.feed(part));
    }
    events.extend(hearer.finish());
    events
        .into_iter()
        .filter_map(|event| match event {
            Event::Piece(piece) => Some(piece),
            _ => None,
        })
        .collect()
}

/// 切出来的片段里整片是零的有几个。
fn zero_pieces(pieces: &[Piece]) -> usize {
    pieces.iter().filter(|piece| all_zero(piece)).count()
}

/// 30 秒的最长改成 3 秒（同 `pause/tests.rs` 里强制切开的那一条），好让强制切开落在拖尾里。
fn short_talks() -> Config {
    Config {
        max_talk: samples(3.0),
        ..Config::default()
    }
}

#[test]
fn speech_then_zeros_ended_by_the_detector_leaves_no_all_zero_piece() {
    // 一、没有拖尾的检测器：一块静的就算说完。
    let mut plain = hearer_with(FakeVad::default(), Config::default());
    let audio = join(&[voice(0.0, 0.5), voice(JIA, 2.0), voice(0.0, 2.0)]);
    let pieces = cut(&mut plain, &audio, None);
    assert_eq!(pieces.len(), 1, "{pieces:?}");
    assert_eq!(zero_pieces(&pieces), 0, "{pieces:?}");

    // 二、静 0.6 秒才算说完（像 Silero 的最短静音）：说完的地方往回挪到静音开始。
    let mut lingering = hearer_with(FakeVad::with_hangover(0.6), Config::default());
    let pieces = cut(&mut lingering, &audio, None);
    assert_eq!(pieces.len(), 1, "{pieces:?}");
    assert_eq!(zero_pieces(&pieces), 0, "{pieces:?}");

    // 三、甲说、停 0.3 秒（拖尾里）、乙说，再整段零：在空隙里换人切开，两片各带一截零，都不是整片零。
    let mut two = hearer_with(FakeVad::with_hangover(0.6), Config::default());
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 2.0),
        voice(0.0, 0.3),
        voice(YI, 2.0),
        voice(0.0, 2.0),
    ]);
    let pieces = cut(&mut two, &audio, None);
    assert_eq!(pieces.len(), 2, "{pieces:?}");
    assert_eq!(zero_pieces(&pieces), 0, "{pieces:?}");

    // 四、强制切开落在拖尾里（甲说到 3.4 秒，3.46 秒切开），随后检测器自己报说完：结尾夹在切点上，切点以后的零不交出去。
    // 另带一个静 0.2 秒就报停顿的检测器，停顿的位置也在切点以前，同样交不出。
    for vad in [
        FakeVad::with_hangover(0.6),
        FakeVad::with_hangover(0.6).pausing(0.2),
    ] {
        let mut long = hearer_with(vad, short_talks());
        let audio = join(&[voice(0.0, 0.5), voice(JIA, 2.9), voice(0.0, 2.0)]);
        let pieces = cut(&mut long, &audio, None);
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        assert_eq!(zero_pieces(&pieces), 0, "{pieces:?}");
    }
}

#[test]
fn ending_the_utterance_in_the_hangover_keeps_the_speech_in_the_piece() {
    // 五、甲说完 0.3 秒、检测器还没报说完的时候就地结束这一句：零跟在甲后面同一片里，不是整片零。
    let mut lingering = hearer_with(FakeVad::with_hangover(0.6), Config::default());
    let audio = join(&[voice(0.0, 0.5), voice(JIA, 2.0), voice(0.0, 2.0)]);
    let pieces = cut(&mut lingering, &audio, Some(2.8));
    assert_eq!(pieces.len(), 1, "{pieces:?}");
    assert_eq!(zero_pieces(&pieces), 0, "{pieces:?}");
}

/// 现状：切得出整片是零的那一条路。甲说到 3.4 秒；到了最长（3 秒，区间从 0.48 秒起）在 3.456 秒强制切开，那时检测器还在
/// 拖尾里（静 0.6 秒才算说完），后面另起的区间里只有零；3.8 秒就地结束这一句，[`Hearer::finish`] 把 `[3.456, 3.8)` 整段
/// 零当成一个片段交出去（太短不算声纹，沿用前一片的甲）。真的引擎里 30 秒的最长、Silero 的拖尾、「对它说」在人说话中途被
/// 关掉（`EndUtterance`）凑在一起时走的就是这一条。
#[test]
fn a_forced_cut_in_the_hangover_then_ending_the_utterance_gives_an_all_zero_piece() {
    let mut long = hearer_with(FakeVad::with_hangover(0.6), short_talks());
    let audio = join(&[voice(0.0, 0.5), voice(JIA, 2.9), voice(0.0, 2.0)]);
    let pieces = cut(&mut long, &audio, Some(3.8));
    assert_eq!(pieces.len(), 2, "{pieces:?}");
    assert!(!all_zero(&pieces[0]), "{pieces:?}");
    assert!(all_zero(&pieces[1]), "{pieces:?}");
    let forced = u64::try_from(samples(3.456)).unwrap();
    let ended = u64::try_from(samples(3.8)).unwrap();
    assert_eq!(
        (pieces[1].start, pieces[1].end),
        (forced, ended),
        "{pieces:?}"
    );
}
