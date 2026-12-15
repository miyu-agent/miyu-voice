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
///
/// 「停了一下」（[`Vad::voiced`]，施工 LV-6）：默认跟着 [`Vad::speaking`]（不报停顿）；[`FakeVad::pausing`] 设了以后，连着
/// 静够那么久就报「没有」，一块有声的就报「有」。[`FakeVad::script`] 照脚本报：位置过了某一处以后报那一处写的值，盖过按幅度
/// 判的；滞后照那一处写的「真实的位置」算。
#[derive(Default)]
pub struct FakeVad {
    speaking: bool,
    /// 连着静了多少个采样。
    quiet: usize,
    /// 连着有声多少个采样。
    loud: usize,
    /// 刚交的那一块多长。
    block: usize,
    /// 静够多少个采样才算说完。
    hangover: usize,
    /// 静够多少个采样就算停了一下；0 是不单报。
    pause: usize,
    /// 按幅度判的「有没有人声」（`pause` 不是 0 时用）。
    voiced: bool,
    /// 照脚本报的「有没有人声」：从哪个采样位置起（交的块盖过这个位置以后）报什么、真实变的位置在哪里。
    script: Vec<(u64, bool, u64)>,
    /// 一共交了多少个采样。
    position: u64,
}

impl FakeVad {
    /// 连着静 `seconds` 秒才算说完。
    pub fn with_hangover(seconds: f32) -> FakeVad {
        FakeVad {
            hangover: samples(seconds),
            ..FakeVad::default()
        }
    }

    /// 连着静 `seconds` 秒就报「停了一下」。
    pub fn pausing(mut self, seconds: f32) -> FakeVad {
        self.pause = samples(seconds).max(1);
        self
    }

    /// 照脚本报「有没有人声」：`(报的秒, 有没有, 真实变的秒)`，过了报的那个位置以后报那个值，滞后照真实的位置算。
    pub fn script(mut self, steps: &[(f32, bool, f32)]) -> FakeVad {
        let position = |seconds: f32| u64::try_from(samples(seconds)).unwrap_or(0);
        self.script = steps
            .iter()
            .map(|(at, voiced, real)| (position(*at), *voiced, position(*real)))
            .collect();
        self
    }

    /// 脚本里眼下生效的那一处：真实的位置和值。
    fn scripted(&self) -> Option<(u64, bool)> {
        self.script
            .iter()
            .rev()
            .find(|(from, _, _)| *from < self.position)
            .map(|(_, voiced, real)| (*real, *voiced))
    }

    /// 刚交的那一块的开头比 `from` 晚多少个采样。
    fn back_to(&self, from: u64) -> usize {
        let block_start = self.position - u64::try_from(self.block).unwrap_or(0);
        usize::try_from(block_start.saturating_sub(from)).unwrap_or(0)
    }
}

impl Vad for FakeVad {
    fn accept(&mut self, samples: &[f32]) {
        let sum: f32 = samples.iter().map(|s| s.abs()).sum();
        self.block = samples.len();
        self.position += u64::try_from(samples.len()).unwrap_or(0);
        if sum > LOUD * len(samples.len()) {
            self.quiet = 0;
            self.loud += samples.len();
            self.speaking = true;
            self.voiced = true;
        } else {
            self.loud = 0;
            self.quiet += samples.len();
            if self.quiet >= self.hangover {
                self.speaking = false;
            }
            if self.quiet >= self.pause {
                self.voiced = false;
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

    fn voiced(&self) -> bool {
        match self.scripted() {
            Some((_, voiced)) => voiced,
            None if self.pause == 0 => self.speaking,
            None => self.voiced && self.speaking,
        }
    }

    fn pause_lag(&self) -> usize {
        match self.scripted() {
            Some((from, _)) => self.back_to(from),
            None => self.lag(),
        }
    }

    fn resume_lead(&self) -> usize {
        match self.scripted() {
            Some((from, _)) => self.back_to(from),
            None => self.loud.saturating_sub(self.block),
        }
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
