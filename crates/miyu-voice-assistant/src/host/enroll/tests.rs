use voice_hear::{Embedder, RATE, Vad};

use super::{Collector, TARGET_MS, level};

/// 假的人声检测：一块里有幅度过 0.05 的采样就算有人声。
pub struct LoudVad(pub bool);

impl Vad for LoudVad {
    fn accept(&mut self, samples: &[f32]) {
        self.0 = samples.iter().any(|x| x.abs() > 0.05);
    }

    fn speaking(&self) -> bool {
        self.0
    }
}

/// 假的声纹提取：交回和交来的声音一样长、每一格是头一个采样的向量（交来的是空的就算不出来），测试照长度看算了多长的声音。
pub struct EchoEmbedder;

impl Embedder for EchoEmbedder {
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        samples.first().map(|first| vec![*first; samples.len()])
    }
}

fn collector() -> Collector {
    Collector::new(Box::new(LoudVad(false)), Box::new(EchoEmbedder))
}

#[test]
fn only_voiced_blocks_count_and_the_target_ends_it() {
    let mut collector = collector();
    // 1 秒静音、1 秒人声，零碎地交（不是整块的也照块算）。
    collector.feed(&vec![0.0; RATE]);
    assert_eq!(collector.voiced_ms(), 0);
    assert!(collector.level() < f32::EPSILON);
    for _ in 0..10 {
        collector.feed(&vec![0.3; RATE / 10]);
    }
    let first = collector.voiced_ms();
    assert!((960..=1000).contains(&first), "{first}");
    assert!(collector.level() > 0.8, "{}", collector.level());
    assert!(!collector.full());
    for _ in 0..10 {
        collector.feed(&vec![0.3; RATE]);
    }
    assert!(collector.full());
    assert!(collector.voiced_ms() >= TARGET_MS);
    let voice = collector.voice().unwrap();
    assert_eq!(voice.len(), RATE * 10, "声纹最多算 10 秒");
}

#[test]
fn a_file_is_taken_whole_up_to_ten_seconds() {
    let mut collector = collector();
    assert_eq!(
        collector.file_voice(&vec![0.3; RATE - 1]).unwrap_err().0,
        "bad_params"
    );
    let (voice, ms) = collector.file_voice(&vec![0.3; RATE * 3 / 2]).unwrap();
    assert_eq!((voice.len(), ms), (RATE * 3 / 2, 1500));
    let (voice, ms) = collector.file_voice(&vec![0.3; RATE * 12]).unwrap();
    assert_eq!((voice.len(), ms), (RATE * 10, 10_000));
}

#[test]
fn level_is_zero_to_one() {
    assert!(level(&[]) < f32::EPSILON);
    assert!(level(&[0.0; 512]) < f32::EPSILON);
    assert!((level(&[1.0; 512]) - 1.0).abs() < f32::EPSILON);
    assert!(level(&[0.001; 512]) < 1e-3, "-60 dB");
    assert!((level(&[0.0316; 512]) - 0.5).abs() < 0.01, "-30 dB");
}
