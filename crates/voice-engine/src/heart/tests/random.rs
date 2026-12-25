//! 随机的几场：人声（有当中停一下又接着说的）、认字很慢、弹幕、付费的、按键、界面里按停止、外面开的轮、用工具、合成不了、嘴播到
//! 一半出错、嘴播完了不报，从引擎的入口走到出口。对的账只看交给头脑、嘴的：
//! 每一条恰好一个结局；开了的轮都会结束；安静以后不会卡住；有人声的时候不出声（剩不到 0.5 秒的那一句除外）；一次只念一句。

use std::collections::{BTreeMap, BTreeSet};

use voice_turn::{NEARLY_MS, State};

use super::stage::{Call, Plays, Stage};
use crate::{Control, Entry, Msg, RoundState, Spoken, Thought, Written};

/// 走几场、每一场来多少次事。
const SEEDS: u64 = 12;
const EVENTS: usize = 2_500;
const OUTSIDE: u64 = 1 << 32;

/// 小小的随机数（SplitMix64）。
struct Random(u64);

impl Random {
    fn within(&mut self, from: u64, to: u64) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        from + (value ^ (value >> 31)) % (to - from)
    }
}

#[derive(Default)]
struct Ledger {
    /// 看到账上第几笔了。
    seen: usize,
    settled: BTreeSet<u64>,
    /// 头脑那一头正在跑的一轮。
    running: Option<u64>,
    /// 等外面开的那一轮完了才开的（宿主那一头 `round.rs` 的第 3 条保证）。
    waiting: Option<u64>,
    opened: BTreeSet<u64>,
    /// 报了开口、还没报停的人声从什么时候开始。
    voice: Option<u64>,
    /// 正在念的一句什么时候念完。
    playing: Option<u64>,
    counts: BTreeMap<&'static str, u64>,
}

impl Ledger {
    fn count(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }

    /// 头脑、嘴又被叫了几次。
    fn look(&mut self, stage: &mut Stage, random: &mut Random) {
        let fresh = stage.since(self.seen);
        self.seen += fresh.len();
        for (at, call) in &fresh {
            match call {
                Call::Open { round, .. } => {
                    self.count("开");
                    let foreign = self.running.is_none_or(|one| one > OUTSIDE);
                    assert!(foreign && self.waiting.is_none(), "一次只有一轮");
                    // 到点的事先做，同一毫秒里开的口排在它后面。
                    let speaking = self.voice.is_some_and(|since| since < *at);
                    assert!(!speaking, "有人在说话，不开始想");
                    self.waiting = Some(*round);
                    self.opened.insert(*round);
                }
                Call::Interrupt(round) => {
                    self.running.take_if(|one| *one == *round);
                    self.waiting.take_if(|one| *one == *round);
                }
                Call::Join(round, id) => {
                    self.count("并");
                    let joined = self.running == Some(*round);
                    let told = Thought::Joined {
                        round: *round,
                        id: *id,
                        joined,
                    };
                    stage.schedule(at + random.within(1, 200), Msg::Brain(told));
                }
                Call::Settle(id, _) => {
                    self.count("结局");
                    assert!(self.settled.insert(*id), "{id} 有两个结局");
                }
                Call::Play(_) => {
                    self.count("念");
                    assert!(self.voice.is_none(), "有人声的时候开始念");
                    assert_eq!(self.playing, None, "一次只念一句");
                    self.playing = stage.sounds_until();
                    match stage.mouth {
                        Plays::Through => {}
                        Plays::Breaks => self.count("嘴出错"),
                        Plays::Forgets => self.count("嘴不报"),
                    }
                }
                Call::Stop => self.playing = None,
                _ => {}
            }
        }
        if self.running.is_none()
            && let Some(round) = self.waiting.take()
        {
            self.running = Some(round);
            write(stage, random, stage.now, round);
        }
        if let (Some(since), Some(ends)) = (self.voice, self.playing) {
            assert!(ends < since + NEARLY_MS, "有人声的时候还在念");
        }
    }

    /// 头脑、嘴、听的那一头要报的事，报以前先记下。
    fn before(&mut self, now: u64, msg: &Msg) {
        match msg {
            Msg::Onset { .. } | Msg::Resume { .. } => self.voice = Some(now),
            Msg::Pause { .. } | Msg::Quiet { .. } => self.voice = None,
            Msg::Mouth(Spoken::Ended { .. } | Spoken::Failed { .. }) => self.playing = None,
            Msg::Brain(Thought::Ended { round } | Thought::Failed { round }) => {
                self.running.take_if(|one| *one == *round);
            }
            _ => {}
        }
    }
}

/// 头脑写一轮：先用不用工具，写几句，怎么结束。
fn write(stage: &mut Stage, random: &mut Random, now: u64, round: u64) {
    let mut at = now + random.within(100, 3_000);
    if random.within(0, 4) == 0 {
        stage.schedule(at, Msg::Brain(Thought::Working { round }));
        at += random.within(100, 20_000);
    }
    let texts = [
        "说一句。",
        "谢谢阿花。第二句。",
        "✗坏的。",
        "（旁白）",
        "半句",
    ];
    for _ in 0..random.within(0, 4) {
        let text = texts[usize::try_from(random.within(0, 5)).unwrap()].to_string();
        stage.schedule(at, Msg::Brain(Thought::Text { round, text }));
        at += random.within(10, 1_500);
    }
    let end = match random.within(0, 10) {
        0 => Thought::Failed { round },
        _ => Thought::Ended { round },
    };
    stage.schedule(at, Msg::Brain(end));
}

/// 走到 `until`，每一步都对账。
fn walk(stage: &mut Stage, ledger: &mut Ledger, random: &mut Random, until: u64) -> usize {
    let mut steps = 0;
    while let Some((at, msg)) = stage.peek(until) {
        if let Some(msg) = msg {
            ledger.before(at, &msg);
        }
        stage.walk(until);
        ledger.look(stage, random);
        steps += 1;
    }
    stage.advance(until);
    steps
}

fn run(seed: u64) -> (usize, BTreeMap<&'static str, u64>) {
    let mut random = Random(seed);
    let mut stage = Stage::new();
    let mut ledger = Ledger::default();
    let mut ids = Vec::new();
    let (mut steps, mut now, mut foreign) = (0, 0, OUTSIDE);
    for _ in 0..EVENTS {
        let busy = random.within(0, 3) > 0;
        now += random.within(10, if busy { 2_000 } else { 9_000 });
        steps += walk(&mut stage, &mut ledger, &mut random, now);
        stage.clip_ms = random.within(300, 4_000);
        stage.synth_ms = random.within(20, 800);
        stage.mouth = match random.within(0, 20) {
            0 => Plays::Breaks,
            1 => Plays::Forgets,
            _ => Plays::Through,
        };
        // 认字最慢的比等它的 3 秒还长。
        let slow = random.within(0, 5) == 0;
        stage.ear_ms = random.within(50, if slow { 6_000 } else { 800 });
        if stage.ear_ms > 3_000 {
            ledger.count("认字很慢");
        }
        match random.within(0, 100) {
            0..40 => {
                let text = ["", "", "随便说说", "小满，你说", "别说了", "嗯"];
                let text = text[usize::try_from(random.within(0, 6)).unwrap()];
                let ms = random.within(100, 4_000);
                let speaker = if random.within(0, 2) == 0 {
                    "阿青"
                } else {
                    "小林"
                };
                stage.voice(now, ms, &[(speaker, text)]);
                if ms > 2_000 && random.within(0, 2) == 0 {
                    ledger.count("接着说");
                    stage.schedule(now + 800, Msg::Pause { at: now + 700 });
                    let again = now + 800 + random.within(50, 500);
                    stage.schedule(again, Msg::Resume { at: again });
                }
                // 听的那一头一段完了才有下一段。
                now += ms + 600;
                steps += walk(&mut stage, &mut ledger, &mut random, now);
            }
            40..70 => ids.push(stage.chat(now)),
            70..80 => ids.push(stage.paid(now, &["阿花"])),
            80..84 => {
                let id = stage.book.id();
                ids.push(id);
                let text = "我打的字".to_string();
                stage.at(now, Msg::Written(Written::Owner { id, text }));
            }
            84..86 => stage.press(now, Control::Stop),
            86..88 => stage.press(now, Control::Scene),
            88..90 => {
                if let Some(round) = ledger.running {
                    ledger.count("界面里停");
                    stage.at(now, Msg::Brain(Thought::Stopped { round }));
                }
            }
            90..93 => stage.press(now, Control::Talk(true)),
            // 外面开的一轮，等头脑手上没有轮的时候才报。
            _ if ledger.running.is_none() && ledger.waiting.is_none() => {
                ledger.count("外面开的");
                foreign += 1;
                ledger.running = Some(foreign);
                write(&mut stage, &mut random, now, foreign);
                ids.push(stage.foreign(now, foreign, random.within(0, 2) == 0));
                ledger.opened.insert(foreign);
            }
            _ => {}
        }
        ledger.look(&mut stage, &mut random);
    }
    // 再也没有人说话：都要有结局。
    let end = now + 900_000;
    steps += walk(&mut stage, &mut ledger, &mut random, end);
    assert_eq!(stage.heart.state(), State::Listen, "卡住了");
    let spoken = stage.pick(|call| matches!(call, Call::Record(_)).then_some(()));
    assert_eq!(
        ledger.settled.len(),
        ids.len() + spoken.len(),
        "每一条都有结局"
    );
    assert!(ids.iter().all(|id| ledger.settled.contains(id)));
    let mut rounds: BTreeMap<u64, Vec<RoundState>> = BTreeMap::new();
    for entry in stage.entries() {
        if let Entry::Round { round, state } = entry {
            rounds.entry(round).or_default().push(state);
        }
    }
    for round in &ledger.opened {
        let states = rounds.remove(round).unwrap_or_default();
        // 安静期里来的外面开的一轮当场打断，不算开始过。
        let refused = *round > OUTSIDE && states.is_empty();
        let ended = states.len() == 2 && states[0] == RoundState::Started;
        assert!(refused || ended, "第 {round} 轮：{states:?}");
    }
    assert!(rounds.is_empty(), "没有开过的轮：{rounds:?}");
    let held = stage.heart.held();
    let left = (held.speech, held.given, held.clips, held.chats);
    assert_eq!(left, (0, 0, 0, 0));
    (steps, ledger.counts)
}

#[test]
fn random_streams_keep_their_promises() {
    let mut steps = 0;
    for seed in 0..SEEDS {
        let (more, counts) = run(seed);
        println!("{seed}: {more} {counts:?}");
        assert!(counts.len() == 10, "{counts:?}");
        steps += more;
    }
    println!("一共 {steps} 步");
}
