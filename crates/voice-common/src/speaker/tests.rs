use std::num::NonZero;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rodio::Player;
use rodio::buffer::SamplesBuffer;

use super::{Counted, STALL, Tap, Tapped, Watch};
use super::{Speaker, Tracked};

/// 音箱一直在取的不算卡住；取走的数停在那里过了时限才算（施工 VO-30：断开的音箱再也不取，原来就一直等下去）。
#[test]
fn a_speaker_that_stops_taking_sound_counts_as_stalled_after_the_limit() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut watch = Watch::new(start);
    // 开头声卡还在醒：没取走，没到时限，不算。
    assert!(!watch.stalled(0, at(1_900), STALL));
    // 取了：时限从这时重新算。
    assert!(!watch.stalled(480, at(1_950), STALL));
    assert!(!watch.stalled(960, at(3_000), STALL));
    assert!(!watch.stalled(960, at(4_999), STALL));
    // 停在 960 整整两秒：卡住了。
    assert!(watch.stalled(960, at(5_000), STALL));
    // 一开始就一点没取（开了个已经断开的音箱）：两秒到了也算。
    let mut dead = Watch::new(start);
    assert!(dead.stalled(0, at(2_000), STALL));
}

/// 套上计数的：声卡拿到的采样不变，取走一个数一个。
#[test]
fn counted_passes_samples_through_and_counts_them() {
    let pulled: Arc<AtomicU64> = Arc::default();
    let samples: Vec<f32> = (0..30u8).map(|i| f32::from(i) / 30.0).collect();
    let source = SamplesBuffer::new(
        NonZero::new(2).unwrap(),
        NonZero::new(1000).unwrap(),
        samples.clone(),
    );
    let mut counted = Counted::new(source, Arc::clone(&pulled));
    let first: Vec<f32> = counted.by_ref().take(10).collect();
    assert_eq!(first, samples[..10]);
    assert_eq!(pulled.load(Ordering::SeqCst), 10);
    let rest: Vec<f32> = counted.collect();
    assert_eq!(rest, samples[10..]);
    assert_eq!(pulled.load(Ordering::SeqCst), 30);
}

/// 两个声道的一段套上旁听：声卡照样拿到原来的采样，旁听的拿到平均成一个声道的、一块约 10 毫秒，最后不满一块的也交。
#[test]
fn tap_hears_mono_blocks_and_passes_samples_through() {
    let heard: Arc<Mutex<Vec<(usize, u32)>>> = Arc::default();
    let all: Arc<Mutex<Vec<f32>>> = Arc::default();
    let (blocks, samples) = (Arc::clone(&heard), Arc::clone(&all));
    let tap: Tap = Arc::new(move |block, rate| {
        blocks.lock().unwrap().push((block.len(), rate));
        samples.lock().unwrap().extend_from_slice(block);
    });
    // 1000 Hz、两个声道、25 帧：左 0.5、右 -0.1，平均 0.2。
    let stereo: Vec<f32> = (0..25).flat_map(|_| [0.5, -0.1]).collect();
    let source = SamplesBuffer::new(
        NonZero::new(2).unwrap(),
        NonZero::new(1000).unwrap(),
        stereo.clone(),
    );
    let passed: Vec<f32> = Tapped::new(source, tap).collect();
    assert_eq!(passed, stereo);
    assert_eq!(*heard.lock().unwrap(), [(10, 1000), (10, 1000), (5, 1000)]);
    assert!(all.lock().unwrap().iter().all(|s| (s - 0.2).abs() < 1e-6));
}

/// 照放的那一路接上一段（施工 LV-4）：不连声卡的 [`Player`]（交回它的输出，测试自己当声卡来取），记成正在放的那一段，套上
/// 计数交给它。交回这一段的 `Player`、输出、取走的计数。
fn start(
    speaker: &Speaker,
    channels: u16,
    rate: u32,
    samples: Vec<f32>,
) -> (
    Arc<Player>,
    rodio::queue::SourcesQueueOutput,
    Arc<AtomicU64>,
) {
    let (player, out) = Player::new();
    let player = Arc::new(player);
    let pulled: Arc<AtomicU64> = Arc::default();
    speaker.inner.track(&player, &pulled, channels, rate);
    let source = SamplesBuffer::new(
        NonZero::new(channels).unwrap(),
        NonZero::new(rate).unwrap(),
        samples,
    );
    player.append(Counted::new(source, Arc::clone(&pulled)));
    (player, out, pulled)
}

/// 施工 LV-4：音量夹在 0 到 1 里、不是数的不理、默认 1；改了以后下一段一开始就是这个音量。
#[test]
fn the_volume_is_clamped_and_the_next_segment_starts_with_it() {
    let speaker = Speaker::default();
    let volume = || speaker.inner.now.lock().unwrap().volume;
    assert_eq!(volume(), None);
    let (player, _out, _) = start(&speaker, 1, 1000, vec![0.8; 10]);
    assert!((player.volume() - 1.0).abs() < f32::EPSILON);
    speaker.set_volume(2.0);
    assert_eq!(volume(), Some(1.0));
    speaker.set_volume(-0.5);
    assert_eq!(volume(), Some(0.0));
    speaker.set_volume(f32::NAN);
    assert_eq!(volume(), Some(0.0));
    speaker.set_volume(0.25);
    // 1000 Hz 单声道，幅度 0.8：头一个采样就是 0.8 × 0.25。
    let (player, mut out, _) = start(&speaker, 1, 1000, vec![0.8; 100]);
    assert!((player.volume() - 0.25).abs() < f32::EPSILON);
    let first = out.next().unwrap();
    assert!((first - 0.2).abs() < 1e-6, "{first}");
    // 再下一段也沿用。
    let (next, mut next_out, _) = start(&speaker, 1, 1000, vec![0.8; 100]);
    assert!((next.volume() - 0.25).abs() < f32::EPSILON);
    assert!((next_out.next().unwrap() - 0.2).abs() < 1e-6);
}

/// 施工 LV-4：正在放的那一段改音量立刻生效（rodio 每 5 毫秒的声音看一次，1000 Hz 单声道是 5 个采样）。
#[test]
fn changing_the_volume_reaches_the_segment_being_played() {
    let speaker = Speaker::default();
    speaker.set_volume(0.25);
    let (player, mut out, _) = start(&speaker, 1, 1000, vec![0.8; 100]);
    assert!((out.next().unwrap() - 0.2).abs() < 1e-6);
    speaker.set_volume(1.0);
    assert!((player.volume() - 1.0).abs() < f32::EPSILON);
    let later: Vec<f32> = out.by_ref().take(10).collect();
    assert!((later[9] - 0.8).abs() < 1e-6, "{later:?}");
}

/// 施工 LV-4：没有在放时 `position()` 是 `None`；放完了、离开了也是。
#[test]
fn position_is_none_when_nothing_is_playing() {
    let speaker = Speaker::default();
    assert_eq!(speaker.position(), None);
    let (player, mut out, _) = start(&speaker, 1, 1000, vec![0.5; 20]);
    assert_eq!(speaker.position(), Some(0));
    // 取完这一段（再多取一个，队列换到下一段静音），这一段放完了。
    let _: Vec<f32> = out.by_ref().take(21).collect();
    assert!(player.empty());
    assert_eq!(speaker.position(), None);
    // 离开时清掉自己那一段；别人的那一段不清。
    let (other, _out, _) = start(&speaker, 1, 1000, vec![0.5; 20]);
    drop(Tracked(&speaker.inner, Arc::clone(&player)));
    assert_eq!(speaker.position(), Some(0));
    drop(Tracked(&speaker.inner, other));
    assert_eq!(speaker.position(), None);
}

/// 施工 LV-4：放了一部分时报的毫秒数和声卡取走的采样对得上。单声道 1000 Hz 取走 250 个是 250 毫秒；
/// 双声道 1000 Hz 取走 500 个（各声道交错）也是 250 毫秒。
#[test]
fn position_follows_the_samples_taken_mono_and_stereo() {
    let speaker = Speaker::default();
    let (_mono, mut out, pulled) = start(&speaker, 1, 1000, vec![0.5; 1000]);
    let _: Vec<f32> = out.by_ref().take(250).collect();
    assert_eq!(pulled.load(Ordering::SeqCst), 250);
    assert_eq!(speaker.position(), Some(250));

    let (_stereo, mut out, pulled) = start(&speaker, 2, 1000, vec![0.5; 2000]);
    let _: Vec<f32> = out.by_ref().take(500).collect();
    assert_eq!(pulled.load(Ordering::SeqCst), 500);
    assert_eq!(speaker.position(), Some(250));
    // 48 kHz 双声道取走 9600 个是 100 毫秒。
    let (_hi, mut out, _) = start(&speaker, 2, 48_000, vec![0.5; 96_000]);
    let _: Vec<f32> = out.by_ref().take(9_600).collect();
    assert_eq!(speaker.position(), Some(100));
}

/// 施工 LV-12：一段音频多长，用放的那个解码器数：wav 照实算；读不出来的（随便几个字节）报错。
#[test]
fn the_length_comes_from_the_same_decoder() {
    let wav = crate::audio::write_wav(&vec![0.1; 16_000 * 3 / 2], 16_000);
    assert_eq!(super::duration_ms(&wav).ok(), Some(1_500));
    assert!(matches!(
        super::duration_ms(b"not audio at all"),
        Err(super::PlayError::BadAudio(_))
    ));
}
