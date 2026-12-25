//! 随机的几场，从头走到尾：真的引擎（连同「什么时候说」）、真的 [`TalkBrain`] 和 [`Desk`]，对着假的核心（`host/round` 的那一个：一次
//! 只跑一轮）。人声、弹幕、付费的、主人打的字、外面开的轮、按键、界面里的停止、换场景、核心拒了、话没记进去、推送和调用快慢不一。
//!
//! 对的账：每一条恰好一个结局，没回的文字恰好推一次 `dropped`；开了的轮都结束；没有哪一轮开在另一轮没停的时候，打断不停错自己开的
//! 轮；有人声的时候不出声（剩不到 0.5 秒的那一句除外）；安静以后不会卡住。

mod core;
mod outside;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

use miyu_ext::FakeCore;
use serde_json::Value;
use voice_engine::{
    Brain, Clip, Control, EngineConfig, Entry, Heard, Heart, Job, Line, Log, Mouth, Msg, Played,
    RoundState, Spoken, Thought, Transcript,
};
use voice_turn::{NEARLY_MS, Outcome};

use super::scene::live_rig;
use super::{Recorder, notices};
use crate::host::desk::{Desk, OUTSIDE, SPOKEN, Shared, TalkBrain, Text, Work};
use crate::host::journal::{EngineLog, Journal};
use crate::host::notify::Notifier;
use crate::host::round::tests::random::Random;
use crate::host::words::since::{Item, Kind};

use self::core::{HOME, Sims};

/// 走几场、每一场至少多少件事。
const SEEDS: u64 = 20;
const STEPS: usize = 15_000;

/// 引擎叫头脑的，先记一笔再照样交过去。
struct Watched {
    brain: TalkBrain,
    book: Arc<Mutex<Book>>,
}

/// 只照引擎叫的、记录的另外记的一份账。
#[derive(Default)]
struct Book {
    /// 交给引擎的每一条，还没有结局的。
    items: BTreeSet<u64>,
    /// 没有回的文字。
    lost: Vec<u64>,
    opened: BTreeSet<u64>,
    states: BTreeMap<u64, Vec<RoundState>>,
    counts: BTreeMap<&'static str, u64>,
}

impl Book {
    fn count(&mut self, what: &'static str) {
        *self.counts.entry(what).or_default() += 1;
    }
}

impl Brain for Watched {
    fn record(&mut self, line: &Line) -> u64 {
        let id = self.brain.record(line);
        self.book.lock().unwrap().items.insert(id);
        id
    }

    fn open(
        &mut self,
        round: u64,
        items: &[u64],
        owner: bool,
        names: &[String],
        unheard: &[u64],
    ) -> bool {
        let mut book = self.book.lock().unwrap();
        book.count("开");
        book.opened.insert(round);
        assert!(items.iter().all(|id| book.items.contains(id)), "{items:?}");
        self.brain.open(round, items, owner, names, unheard)
    }

    fn interrupt(&mut self, round: u64) {
        self.book.lock().unwrap().count("打断");
        self.brain.interrupt(round);
    }

    fn join(&mut self, round: u64, id: u64) -> bool {
        self.book.lock().unwrap().count("并");
        self.brain.join(round, id)
    }

    fn settle(&mut self, id: u64, outcome: Outcome) {
        let mut book = self.book.lock().unwrap();
        assert!(book.items.remove(&id), "{id} 只有一个结局");
        if outcome != Outcome::Answered && id < SPOKEN {
            book.lost.push(id);
        }
        book.count(match outcome {
            Outcome::Answered => "回了",
            Outcome::Silent => "选择不说",
            Outcome::Dropped => "丢掉",
        });
        self.brain.settle(id, outcome);
    }

    fn cut(&mut self, round: u64, heard: Option<&Heard>, unsaid: &[String], lost: &[String]) {
        self.brain.cut(round, heard, unsaid, lost);
    }

    fn owners(&self) -> Option<Vec<String>> {
        self.brain.owners()
    }
}

struct Entries(EngineLog, Arc<Mutex<Book>>);

impl Log for Entries {
    fn record(&mut self, entry: &Entry) {
        if let Entry::Round { round, state } = entry {
            let mut book = self.1.lock().unwrap();
            book.states.entry(*round).or_default().push(*state);
        }
        self.0.record(entry);
    }
}

/// 嘴：叫停过几次、正在播的从什么时候开始；钟是共用的。
#[derive(Default)]
struct Lips {
    stops: AtomicU64,
    since: Mutex<Option<u64>>,
    now: AtomicU64,
}

impl Mouth for Lips {
    fn play(&self, _clip: &Clip) -> Played {
        Played::Finished
    }

    fn stop(&self) {
        self.stops.fetch_add(1, Ordering::SeqCst);
    }

    fn position(&self) -> Option<u64> {
        let since = *self.since.lock().unwrap();
        since.map(|since| self.now.load(Ordering::SeqCst) - since)
    }
}

type Task = Box<dyn FnOnce(&mut World)>;

struct World {
    random: Random,
    now: u64,
    order: u64,
    due: BTreeMap<(u64, u64), Task>,
    /// 报引擎的、核心推来的各走一条路，同一条路上的照先后到。
    up: u64,
    push: u64,
    heart: Heart,
    desk: Desk,
    /// 引擎排给宿主的；宿主那条队；它做手上这一件要到什么时候。
    work: Receiver<Work>,
    queue: VecDeque<Work>,
    free: u64,
    told: Arc<Recorder>,
    book: Arc<Mutex<Book>>,
    mouth: Arc<Lips>,
    sims: Arc<Mutex<Sims>>,
    dropped: Arc<Mutex<Vec<Value>>>,
    /// 等着合成的：轮、句；有一句正在合成。
    queued: VecDeque<(u64, u64)>,
    making: bool,
    /// 在播的：哪一次、什么时候播完。
    playing: Option<(u64, u64)>,
    stops: u64,
    /// 有人声，从什么时候开始。
    voice: Option<u64>,
    /// 现在的会话，换场景一说就算换了。
    session: &'static str,
    switching: bool,
    open: bool,
    steps: usize,
    _core: FakeCore,
}

impl World {
    fn new(seed: u64) -> World {
        let (core, client) = live_rig();
        let journal = Arc::new(Journal::new(None));
        let sims = Sims::serve(&core, &journal);
        let shared = Arc::new(Shared::default());
        *shared.owners.lock().unwrap() = vec!["阿青".to_string()];
        let told = Arc::new(Recorder::default());
        let _ = shared.engine.set(Box::new(Arc::clone(&told)));
        let dropped = notices(&shared);
        let (sender, work) = channel();
        let book: Arc<Mutex<Book>> = Arc::default();
        let lips: Arc<Lips> = Arc::default();
        let notifier = Arc::new(Notifier::new(Arc::clone(&shared)));
        let log = EngineLog::new(Arc::clone(&journal), notifier, Arc::clone(&shared));
        let brain = Watched {
            brain: TalkBrain::new(sender, Arc::clone(&shared)),
            book: Arc::clone(&book),
        };
        let config = EngineConfig {
            names: vec!["小满".to_string()],
            ..EngineConfig::default()
        };
        let heart = Heart::new(
            config,
            Box::new(brain),
            Arc::<Lips>::clone(&lips),
            Box::new(Entries(log, Arc::clone(&book))),
            Box::new(|text: &str| Some(text.to_string())),
        );
        let (persona, preset) = (String::new(), String::new());
        let mut desk = Desk::new(client, Arc::clone(&shared), journal, persona, preset);
        let clock = Arc::clone(&lips);
        desk.clock = Box::new(move || clock.now.load(Ordering::SeqCst));
        desk.handle(Work::Open);
        let mut world = World {
            random: Random(seed),
            now: 0,
            order: 0,
            due: BTreeMap::new(),
            up: 0,
            push: 0,
            heart,
            desk,
            work,
            queue: VecDeque::new(),
            free: 0,
            told,
            book,
            mouth: lips,
            sims,
            dropped,
            queued: VecDeque::new(),
            making: false,
            playing: None,
            stops: 0,
            voice: None,
            session: HOME,
            switching: false,
            open: true,
            steps: 0,
            _core: core,
        };
        world.plan(0, World::outside);
        world
    }

    fn count(&self, what: &'static str) {
        self.book.lock().unwrap().count(what);
    }

    fn plan(&mut self, after: u64, task: impl FnOnce(&mut World) + 'static) {
        self.order += 1;
        self.due
            .insert((self.now + after, self.order), Box::new(task));
    }

    /// 走到下一件事；什么都没有了是假。
    fn walk(&mut self) -> bool {
        let next = self.due.keys().next().map(|key| key.0);
        let heart = self.heart.deadline();
        let queued = (!self.queue.is_empty()).then_some(self.free);
        // 钟只在队空了的时候到点。
        let rounds = self.desk.rounds.deadline().filter(|_| queued.is_none());
        let rounds = rounds.map(|at| at.max(self.free));
        let Some(at) = [next, heart, queued, rounds].into_iter().flatten().min() else {
            return false;
        };
        self.now = self.now.max(at);
        self.mouth.now.store(self.now, Ordering::SeqCst);
        self.steps += 1;
        if next == Some(at) {
            let (_, task) = self.due.pop_first().unwrap();
            task(self);
        } else if heart == Some(at) {
            self.hears(Msg::Tick);
        } else {
            let work = self.queue.pop_front().unwrap_or(Work::Tick);
            self.serves(work);
        }
        let faults = std::mem::take(&mut self.sims.lock().unwrap().faults);
        assert!(faults.is_empty(), "{faults:?}");
        true
    }

    // ---- 宿主 ----

    fn serves(&mut self, work: Work) {
        let scene = matches!(work, Work::Scene { .. });
        let mut sims = self.sims.lock().unwrap();
        sims.refuses = self.random.chance(3);
        sims.calls = 0;
        drop(sims);
        self.desk.handle(work);
        if self.sims.lock().unwrap().calls > 0 {
            // 偶尔很久才回，队里排着的都跟着晚。
            let slow = if self.random.chance(1) { 80_000 } else { 60 };
            self.free = self.now + self.random.within(1, slow);
        }
        self.pump();
        for thought in self.told.take() {
            if let Thought::Foreign { round, id, .. } = &thought {
                // 宿主现在跟着的会话：换场景排着、还没轮到的时候还是旧的。
                let session = self.desk.shared.session.lock().unwrap().clone();
                let mut sims = self.sims.lock().unwrap();
                let until = sims.cores[session.unwrap().as_str()].seq;
                sims.foreign.insert(*round, (*id - OUTSIDE, until));
            }
            self.tells(Msg::Brain(thought));
        }
        if scene {
            let mut sims = self.sims.lock().unwrap();
            let halting = sims.cores.values().filter_map(|core| core.running.as_ref());
            let halting: Vec<u64> = halting.filter(|one| one.mute).map(|one| one.id).collect();
            sims.left.extend(halting);
            drop(sims);
            self.tells(Msg::Control(Control::Scene));
        }
    }

    /// 宿主报引擎：等手上这一件做完，照先后到。
    fn tells(&mut self, msg: Msg) {
        let at = self.now.max(self.free) + self.random.within(0, 30);
        self.up = self.up.max(at);
        self.plan(self.up - self.now, move |world| {
            if matches!(msg, Msg::Control(Control::Scene)) {
                world.switching = false;
            }
            if let Msg::Brain(Thought::Foreign { round, id, .. }) = &msg {
                let mut book = world.book.lock().unwrap();
                book.count("外面开的");
                assert!(book.items.insert(*id), "{id} 来了两次");
                book.opened.insert(*round);
            }
            world.hears(msg);
        });
    }

    // ---- 引擎 ----

    fn hears(&mut self, msg: Msg) {
        match &msg {
            Msg::Onset { .. } | Msg::Resume { .. } => self.voice = Some(self.now),
            Msg::Pause { .. } | Msg::Quiet { .. } => self.voice = None,
            Msg::Mouth(Spoken::Ended { .. } | Spoken::Failed { .. }) => {
                self.playing = None;
                *self.mouth.since.lock().unwrap() = None;
            }
            _ => {}
        }
        let jobs = self.heart.step(self.now, msg);
        let stops = self.mouth.stops.load(Ordering::SeqCst);
        if std::mem::replace(&mut self.stops, stops) != stops {
            *self.mouth.since.lock().unwrap() = None;
            if let Some((id, _)) = self.playing.take() {
                self.plan(0, move |world| {
                    world.hears(Msg::Mouth(Spoken::Stopped { id }));
                });
            }
        }
        for job in jobs {
            self.job(job);
        }
        if let (Some(since), Some((_, ends))) = (self.voice, self.playing) {
            assert!(ends < since + NEARLY_MS, "有人声的时候还在念");
        }
        self.queue.extend(self.work.try_iter());
    }

    fn job(&mut self, job: Job) {
        match job {
            Job::Recognize { piece, .. } => {
                let texts = ["", "随便说说", "小满，你说", "别说了", "嗯"];
                let text = texts[usize::try_from(self.random.within(0, 5)).unwrap()];
                let text = text.to_string();
                let slow = if self.random.chance(10) { 6_000 } else { 800 };
                let after = self.random.within(50, slow);
                self.plan(after, move |world| {
                    let result = Ok(Transcript { text, clear: true });
                    world.hears(Msg::Transcribed { piece, result });
                });
            }
            Job::Synthesize { round, id, .. } => {
                self.queued.push_back((round, id));
                if !self.making {
                    self.makes();
                }
            }
            // 正在合成的那一句照样会交回来。
            Job::Forget { round } => self.queued.retain(|one| one.0 != round),
            Job::Play { id, stops, .. } if stops != self.stops => {
                self.plan(0, move |world| {
                    world.hears(Msg::Mouth(Spoken::Stopped { id }));
                });
            }
            Job::Play { id, clip, .. } => {
                self.count("念");
                assert!(self.voice.is_none(), "有人声的时候开始念");
                assert_eq!(self.playing, None, "一次只念一句");
                self.playing = Some((id, self.now + clip.duration));
                *self.mouth.since.lock().unwrap() = Some(self.now);
                self.plan(0, move |world| world.lips(Spoken::Started { id }));
                self.plan(clip.duration, move |world| {
                    world.lips(Spoken::Ended { id });
                });
            }
        }
    }

    fn lips(&mut self, spoken: Spoken) {
        let (Spoken::Started { id } | Spoken::Ended { id }) = spoken else {
            return;
        };
        if self.playing.is_some_and(|one| one.0 == id) {
            self.hears(Msg::Mouth(spoken));
        }
    }

    fn makes(&mut self) {
        let Some((round, id)) = self.queued.pop_front() else {
            return;
        };
        self.making = true;
        let clip = Clip {
            audio: vec![1],
            duration: self.random.within(300, 4_000),
        };
        let failed = self.random.chance(5);
        let result = (!failed).then_some(clip).ok_or("坏了".to_string());
        let after = self.random.within(20, 800);
        self.plan(after, move |world| {
            world.hears(Msg::Synthesized { round, id, result });
            world.making = false;
            world.makes();
        });
    }
}

#[test]
fn whole_evenings_from_the_ear_to_the_core_and_back() {
    let mut steps = 0;
    for seed in 1..=SEEDS {
        let mut world = World::new(seed);
        while world.steps < STEPS {
            assert!(world.walk());
        }
        world.open = false;
        world.walk_out();
        if world.desk.rounds.busy() {
            // 要它做的活没有时限：工具一直不回来的，只有「让它停」停得下。
            world.count("工具不回来");
            world.hears(Msg::Control(Control::Stop));
            world.walk_out();
        }
        world.finish();
        steps += world.steps;
        println!("{seed}: {:?}", world.book.lock().unwrap().counts);
    }
    println!("一共 {steps} 步");
}
