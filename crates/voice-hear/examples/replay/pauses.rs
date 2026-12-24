//! 回放的停顿表（施工 LV-6 第四节第 2 条）：把开口、停顿、接着说、结束按「报出来的位置」记下来，结束时照打断规则
//! 推一遍（假定 AI 一直在说）：攒够 `cut_after` 的人声就打断，`cut_after` 取 [`CUT_AFTER`] 里的每一个（第一轮的 700 毫秒、
//! 12-15 定的新默认值 800 毫秒）。新规则用事件里的 `at`（扣掉滞后的真实位置），只在没有停着的
//! 时候到点，到点的时刻不早于引擎知道这一截在说的那一刻；旧规则（LV-5）是「开口的消息到了以后 700 毫秒，结束的消息还没到」。

use voice_hear::Event;

/// 一秒多少个采样（同 `voice_hear::RATE`）。
const RATE: u64 = 16_000;
/// `cut_after` 各算一遍：700、800 毫秒（采样数；现在的规则是 800，`voice_turn::VOICE_MS`）。
const CUT_AFTER: [u64; 2] = [RATE * 7 / 10, RATE * 8 / 10];
/// 旧规则（LV-5）用的 700 毫秒。
const OLD_CUT: u64 = RATE * 7 / 10;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pause,
    Resume,
}

/// 一个人声区间。
struct Interval {
    /// 开始：有开口的是开口的 `at`，没有的是头一个片段的开头。
    start: u64,
    end: u64,
    /// 开口：报出来的位置、`at`。
    onset: Option<(u64, u64)>,
    /// 停顿和接着说：报出来的位置、种类、`at`。
    steps: Vec<(u64, Kind, u64)>,
    /// 结束报出来的位置。
    quiet: u64,
}

#[derive(Default)]
pub struct Pauses {
    intervals: Vec<Interval>,
    start: Option<u64>,
    onset: Option<(u64, u64)>,
    steps: Vec<(u64, Kind, u64)>,
}

impl Pauses {
    /// 一个事件，`now` 是报出来时的位置。
    pub fn event(&mut self, now: u64, event: &Event) {
        match event {
            Event::Onset { at } => {
                self.onset = Some((now, *at));
                self.start = Some(self.start.map_or(*at, |start| start.min(*at)));
            }
            Event::Piece(piece) => {
                self.start = Some(
                    self.start
                        .map_or(piece.start, |start| start.min(piece.start)),
                );
            }
            Event::Pause { at } => self.steps.push((now, Kind::Pause, *at)),
            Event::Resume { at } => self.steps.push((now, Kind::Resume, *at)),
            Event::Quiet { at } => {
                self.intervals.push(Interval {
                    start: self.start.take().unwrap_or(*at),
                    end: *at,
                    onset: self.onset.take(),
                    steps: std::mem::take(&mut self.steps),
                    quiet: now,
                });
            }
        }
    }

    /// 在标准错误上打印这张表。`label` 是第二个检测器静多久（秒，或者 off）。
    pub fn report(&self, label: &str, pause_segments: &[(u64, usize)]) {
        let with_onset = self
            .intervals
            .iter()
            .filter(|iv| iv.onset.is_some())
            .count();
        let pauses: usize = self
            .intervals
            .iter()
            .map(|iv| iv.steps.iter().filter(|s| s.1 == Kind::Pause).count())
            .sum();
        let resumes: usize = self
            .intervals
            .iter()
            .map(|iv| iv.steps.iter().filter(|s| s.1 == Kind::Resume).count())
            .sum();
        eprintln!(
            "pause table (second detector {label}): {} intervals, {with_onset} with an onset; {pauses} pauses, {resumes} resumes",
            self.intervals.len()
        );
        self.cut_table();
        let long: Vec<&Interval> = self
            .intervals
            .iter()
            .filter(|iv| iv.end - iv.start >= ms(1_500))
            .collect();
        let long_pauses: usize = long
            .iter()
            .map(|iv| iv.steps.iter().filter(|s| s.1 == Kind::Pause).count())
            .sum();
        let long_samples: u64 = long.iter().map(|iv| iv.end - iv.start).sum();
        #[expect(clippy::cast_precision_loss, reason = "几百个区间、几千万个采样")]
        let (per_interval, per_second) = (
            long_pauses as f64 / long.len().max(1) as f64,
            long_pauses as f64 / (long_samples.max(1) as f64 / RATE as f64),
        );
        eprintln!(
            "  pauses in the >= 1.5 s intervals: {long_pauses} in {}, {per_interval:.2} each, {per_second:.2} per second",
            long.len()
        );
        // 最后一个停顿的位置和结束的位置：两个检测器估的同一处，应当差不多。
        let gaps: Vec<u64> = self
            .intervals
            .iter()
            .filter_map(|iv| {
                let last = iv.steps.last()?;
                (last.1 == Kind::Pause).then(|| iv.end.abs_diff(last.2))
            })
            .collect();
        eprintln!(
            "  last pause vs quiet: {} intervals end on a pause, |gap| {}",
            gaps.len(),
            spread(gaps)
        );
        // 停顿、接着说的位置和第二个检测器自己切的段的尾、头。
        for (kind, what) in [
            (Kind::Pause, "pause vs segment end"),
            (Kind::Resume, "resume vs segment start"),
        ] {
            let gaps: Vec<u64> = self
                .intervals
                .iter()
                .flat_map(|iv| iv.steps.iter())
                .filter(|step| step.1 == kind)
                .filter_map(|step| {
                    pause_segments
                        .iter()
                        .map(|(start, length)| match kind {
                            Kind::Pause => start + u64::try_from(*length).unwrap_or(0),
                            Kind::Resume => *start,
                        })
                        .map(|edge| edge.abs_diff(step.2))
                        .min()
                })
                .collect();
            eprintln!(
                "  {what}: {} marks, {} segments, |gap| {}",
                gaps.len(),
                pause_segments.len(),
                spread(gaps)
            );
        }
    }

    /// 打断表：`cut_after` 各取一个，人声区间按 Silero 看到的长度分档，各有几个、新旧规则各打断几个、开口到打断多久。
    fn cut_table(&self) {
        let bands: [(&str, u64, u64); 5] = [
            ("< 0.5 s", 0, ms(500)),
            ("0.5-0.7 s", ms(500), ms(700)),
            ("0.7-0.9 s", ms(700), ms(900)),
            ("0.9-1.5 s", ms(900), ms(1_500)),
            (">= 1.5 s", ms(1_500), u64::MAX),
        ];
        for cut_after in CUT_AFTER {
            eprintln!("  cut_after {} ms:", cut_after * 1_000 / RATE);
            for (name, low, high) in bands {
                let band: Vec<&Interval> = self
                    .intervals
                    .iter()
                    .filter(|iv| (low..high).contains(&(iv.end - iv.start)))
                    .collect();
                let new: Vec<u64> = band
                    .iter()
                    .filter_map(|iv| {
                        cut(iv, cut_after)
                            .zip(iv.onset)
                            .map(|(at, (_, onset))| at - onset)
                    })
                    .collect();
                let old = band.iter().filter(|iv| cut_old(iv)).count();
                eprintln!(
                    "    {name}: {} intervals; the new rule cuts {}, the old rule (LV-5, 700 ms) cuts {old}; onset -> cut {}",
                    band.len(),
                    new.len(),
                    spread(new)
                );
            }
        }
    }
}

/// 新规则：攒够 `cut_after` 时打断的时刻（采样位置）；不打断是 `None`。
fn cut(iv: &Interval, cut_after: u64) -> Option<u64> {
    let (told, onset) = iv.onset?;
    let mut heard = 0;
    let mut since = Some(onset);
    let mut known = told;
    let steps = iv
        .steps
        .iter()
        .map(|(now, kind, at)| (*now, Some(*kind), *at));
    for (now, kind, at) in steps.chain([(iv.quiet, None, iv.end)]) {
        if let Some(from) = since {
            let due = (from + cut_after.saturating_sub(heard)).max(known);
            if due <= now {
                return Some(due);
            }
        }
        match kind {
            Some(Kind::Pause) => {
                if let Some(from) = since.take() {
                    heard += at.max(from) - from;
                }
            }
            Some(Kind::Resume) => {
                since = Some(at);
                known = now;
            }
            None => return None,
        }
    }
    None
}

/// 旧规则：开口的消息到了 700 毫秒以后，结束的消息还没到。
fn cut_old(iv: &Interval) -> bool {
    iv.onset.is_some_and(|(told, _)| told + OLD_CUT <= iv.quiet)
}

/// 毫秒换成采样数。
fn ms(ms: u64) -> u64 {
    ms * RATE / 1_000
}

/// 中位数、九成位、最大值（毫秒）。
fn spread(mut values: Vec<u64>) -> String {
    if values.is_empty() {
        return "-".to_string();
    }
    values.sort_unstable();
    let pick = |n: usize| values[n.min(values.len() - 1)] * 1_000 / RATE;
    format!(
        "median {} ms, p90 {} ms, max {} ms",
        pick(values.len() / 2),
        pick(values.len() * 9 / 10),
        pick(values.len() - 1)
    )
}
