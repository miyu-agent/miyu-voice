//! 测试用的假后端和假声音：不需要任何模型文件。
//!
//! 假的「声音」是一段固定幅度的直流：幅度代表是谁（甲 0.2、乙 0.4、丙 0.8），0 是静音。假的人声检测看一块里的平均
//! 幅度；假的声纹提取数一段里每个采样最接近谁的幅度，按各人占的比例混出向量（甲、乙、丙各是一个坐标轴）。所以一个窗里
//! 甲占三分之二、乙占三分之一时，它和甲的相似度是 0.89、和乙是 0.45，和真的声纹在换人处的样子差不多。

use crate::{Config, Embedder, Event, Hearer, Piece, RATE, Roster, Vad};

/// 甲、乙、丙的幅度。
pub const JIA: f32 = 0.2;
pub const YI: f32 = 0.4;
pub const BING: f32 = 0.8;
const VOICES: [f32; 3] = [JIA, YI, BING];
/// 平均幅度高过它算有人在说话。
const LOUD: f32 = 0.05;

/// 假的人声检测：一块的平均幅度高过 [`LOUD`] 就是在说。默认没有延迟，一块静的就算说完；
/// [`FakeVad::with_hangover`] 建的要连着静够那么久才算说完（像 Silero 的最短静音），短停顿留在区间里。
#[derive(Default)]
pub struct FakeVad {
    speaking: bool,
    /// 连着静了多少个采样。
    quiet: usize,
    /// 刚交的那一块多长。
    block: usize,
    /// 静够多少个采样才算说完。
    hangover: usize,
}

impl FakeVad {
    /// 连着静 `seconds` 秒才算说完。
    pub fn with_hangover(seconds: f32) -> FakeVad {
        FakeVad {
            hangover: samples(seconds),
            ..FakeVad::default()
        }
    }
}

impl Vad for FakeVad {
    fn accept(&mut self, samples: &[f32]) {
        let sum: f32 = samples.iter().map(|s| s.abs()).sum();
        self.block = samples.len();
        if sum > LOUD * len(samples.len()) {
            self.quiet = 0;
            self.speaking = true;
        } else {
            self.quiet += samples.len();
            if self.quiet >= self.hangover {
                self.speaking = false;
            }
        }
    }

    fn speaking(&self) -> bool {
        self.speaking
    }

    fn lag(&self) -> usize {
        // 真正说完的地方在连着静的那一截的开头，比刚交的那一块的开头早这么多。
        self.quiet.saturating_sub(self.block)
    }
}

/// 假的声纹提取：按各人的采样占多少混出向量；一个有声的采样都没有时算不出来。
#[derive(Default)]
pub struct FakeEmbedder;

impl Embedder for FakeEmbedder {
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        let mut voice = vec![0.0; VOICES.len()];
        for sample in samples.iter().filter(|s| s.abs() > LOUD) {
            let nearest = (0..VOICES.len())
                .min_by(|a, b| {
                    let da = (VOICES[*a] - sample.abs()).abs();
                    let db = (VOICES[*b] - sample.abs()).abs();
                    da.total_cmp(&db)
                })
                .unwrap_or(0);
            voice[nearest] += 1.0;
        }
        voice.iter().any(|x| *x > 0.0).then_some(voice)
    }
}

/// 某个人的声纹（坐标轴）。
pub fn axis(amplitude: f32) -> Vec<f32> {
    VOICES
        .iter()
        .map(|voice| {
            if (voice - amplitude).abs() < 1e-6 {
                1.0
            } else {
                0.0
            }
        })
        .collect()
}

/// `seconds` 秒某个人的声音（`0.0` 是静音）。
pub fn voice(amplitude: f32, seconds: f32) -> Vec<f32> {
    vec![amplitude; samples(seconds)]
}

/// 秒数转成采样数。
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    reason = "测试里的秒数都是正的、不大"
)]
pub fn samples(seconds: f32) -> usize {
    (seconds * RATE as f32).round() as usize
}

/// 采样位置转成秒。
#[expect(clippy::cast_precision_loss, reason = "测试里的位置不大")]
pub fn seconds(position: u64) -> f32 {
    position as f32 / RATE as f32
}

#[expect(clippy::cast_precision_loss, reason = "一块几百个采样")]
fn len(n: usize) -> f32 {
    n as f32
}

/// 拼起来。
pub fn join(parts: &[Vec<f32>]) -> Vec<f32> {
    parts.concat()
}

/// 花名册里登记 `people`（名字和幅度）的一套。
pub fn hearer(people: &[(&str, f32)]) -> Hearer<FakeVad, FakeEmbedder> {
    let mut roster = Roster::new();
    for (name, amplitude) in people {
        assert!(roster.enroll(name, &axis(*amplitude)));
    }
    Hearer::new(FakeVad::default(), FakeEmbedder, Config::default(), roster)
}

/// 每次交 `chunk` 个采样，交完再收尾，交回所有事件。
pub fn hear<E: Embedder>(
    hearer: &mut Hearer<FakeVad, E>,
    audio: &[f32],
    chunk: usize,
) -> Vec<Event> {
    let mut events: Vec<Event> = audio
        .chunks(chunk.max(1))
        .flat_map(|part| hearer.feed(part))
        .collect();
    events.extend(hearer.finish());
    events
}

/// 事件里的片段。
pub fn pieces(events: &[Event]) -> Vec<Piece> {
    events
        .iter()
        .filter_map(|event| match event {
            Event::Piece(piece) => Some(piece.clone()),
            _ => None,
        })
        .collect()
}

/// 片段的说话人名字（不确定的写「?」），方便断言。
pub fn names(pieces: &[Piece]) -> Vec<String> {
    pieces
        .iter()
        .map(|piece| {
            piece
                .speaker
                .as_ref()
                .map_or_else(|| "?".to_string(), ToString::to_string)
        })
        .collect()
}
