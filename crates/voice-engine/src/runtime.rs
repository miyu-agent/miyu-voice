//! 运行时：包在心脏外面的薄薄一层，几个线程和真的钟。
//!
//! | 线程 | 做什么 |
//! |---|---|
//! | 耳朵 | 拿着 `voice_hear::Hearer`，收一块块 16 kHz 的声音，把听到的交给心脏 |
//! | 认字 | 一次认一段，排队最多 [`crate::EngineConfig::pieces_max`] 段 |
//! | 合成 | 一次合一句，照先后；一轮被打断以后，排着没合的丢掉 |
//! | 嘴 | 一次播一段（[`crate::Mouth::play`] 阻塞到播完，所以单有一个线程，心脏不等它） |
//! | 心脏 | 收所有消息，到点自己醒 |
//!
//! 线程之间只用有上限的队列，满了丢最旧的，丢了几件由心脏的线程取走记一笔。没有一个线程拿着锁去调别的 trait。
//!
//! 「停下」和嘴的线程之间有一个小空当：嘴的线程刚决定播这一段、还没真的开始，心脏就叫了停，停的是上一段，这一段接着照常
//! 播出来。所以心脏每叫一次停都数一下，播的活带着交出时的次数（[`crate::Job::Play`]）：嘴的线程开始播以前次数变了的不播；
//! 正好落在那个空当里的，心脏的线程看到「嘴在播一段停下以前排的」就每 10 毫秒再叫一次停，直到嘴的线程回来。

mod queue;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use voice_floor::{Kind, Written};
use voice_hear::{Embedder, Hearer, Vad};

use crate::types::samples_to_ms;
use crate::{
    AUDIO_MAX, Brain, Clip, Control, EngineConfig, Heart, INBOX_MAX, Job, Log, Lost, Mouth, Msg,
    PLAY_MAX, Piece, Played, Recognizer, SPEECH_MAX, Speakable, Spoken, Synthesizer, Thought,
};
use queue::{Bounded, Got, one};

/// 一个线程要做的事。
type Work = Box<dyn FnOnce(&Shared) + Send>;

/// 嘴在播一段停下以前排的段时，心脏的线程隔多久再叫一次停。
const RESTOP: Duration = Duration::from_millis(10);

/// 起引擎要的东西。
pub struct Parts<V, E> {
    /// 听的那一套（人声检测、声纹提取、花名册）。
    pub hearer: Hearer<V, E>,
    /// 认字。
    pub recognizer: Box<dyn Recognizer + Send>,
    /// 头脑。
    pub brain: Box<dyn Brain + Send>,
    /// 合成。
    pub synthesizer: Box<dyn Synthesizer + Send>,
    /// 嘴。
    pub mouth: Arc<dyn Mouth + Send + Sync>,
    /// 记录。
    pub log: Box<dyn Log + Send>,
    /// 「念得出来」的转换。
    pub speakable: Speakable,
    /// 配置。
    pub config: EngineConfig,
}

/// 线程们共用的：钟、队列、嘴。
struct Shared {
    start: Instant,
    audio: Bounded<Vec<f32>>,
    inbox: Bounded<Msg>,
    recognize: Bounded<(u64, Vec<f32>)>,
    synth: Bounded<(u64, u64, String)>,
    play: Bounded<(u64, Clip, u64)>,
    /// 让耳朵就地结束这一句。
    end_utterance: AtomicBool,
    /// 花名册要改的（登记、改名、忘掉），耳朵下一次醒来时照先后改（施工 LV-5、LV-33）。
    enrolls: Mutex<Vec<Enroll>>,
    gate: Gate,
    mouth: Arc<dyn Mouth + Send + Sync>,
}

impl Shared {
    fn new(mouth: Arc<dyn Mouth + Send + Sync>, pieces_max: usize) -> Shared {
        Shared {
            start: Instant::now(),
            audio: Bounded::new(AUDIO_MAX, Vec::len),
            inbox: Bounded::new(INBOX_MAX, one),
            recognize: Bounded::new(pieces_max, one),
            synth: Bounded::new(SPEECH_MAX, one),
            play: Bounded::new(PLAY_MAX, one),
            end_utterance: AtomicBool::new(false),
            enrolls: Mutex::new(Vec::new()),
            gate: Gate::default(),
            mouth,
        }
    }

    /// 起引擎以来多少毫秒：心脏的钟。
    fn now(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn close(&self) {
        self.audio.close();
        self.inbox.close();
        self.recognize.close();
        self.synth.close();
        self.play.close();
    }
}

/// 花名册要改的一件（施工 LV-33）。
enum Enroll {
    /// 登记（同名的换成新的声纹）。
    Add(String, Vec<f32>),
    /// 改名。
    Rename(String, String),
    /// 忘掉名字。
    Forget(String),
}

/// 心脏叫了几次停、嘴的线程正在播的那一段是第几次停以后排的。锁只在读写这两个数时拿着。
#[derive(Default)]
struct Gate {
    state: Mutex<(u64, Option<u64>)>,
}

impl Gate {
    fn with<R>(&self, f: impl FnOnce(&mut (u64, Option<u64>)) -> R) -> R {
        f(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// 心脏叫了一次停。
    fn stopped(&self) {
        self.with(|state| state.0 += 1);
    }

    /// 嘴的线程要开始播一段排的时候停了 `stops` 次的：之后又停过的不播（交回 `false`）。
    fn arm(&self, stops: u64) -> bool {
        self.with(|state| {
            let fresh = state.0 == stops;
            state.1 = fresh.then_some(stops);
            fresh
        })
    }

    /// 嘴的线程播完了。
    fn disarm(&self) {
        self.with(|state| state.1 = None);
    }

    /// 嘴的线程在播一段停下以前排的。
    fn stale(&self) -> bool {
        self.with(|state| state.1.is_some_and(|armed| armed != state.0))
    }
}

/// 心脏手里的嘴：停下时先数一次。
struct Gated(Arc<Shared>);

impl Mouth for Gated {
    fn play(&self, clip: &Clip) -> Played {
        self.0.mouth.play(clip)
    }

    fn set_volume(&self, volume: f32) {
        self.0.mouth.set_volume(volume);
    }

    fn stop(&self) {
        self.0.gate.stopped();
        self.0.mouth.stop();
    }

    fn position(&self) -> Option<u64> {
        self.0.mouth.position()
    }
}

/// 跑着的引擎。丢掉（或者 [`Engine::shutdown`]）时所有线程退出。
pub struct Engine {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

/// 往引擎里交东西的把手，可以复制、交给别的线程。
#[derive(Clone)]
pub struct Handle {
    shared: Arc<Shared>,
}

impl Handle {
    /// 交一块 16 kHz 单声道的声音。
    pub fn hear(&self, samples: Vec<f32>) {
        self.shared.audio.send(samples);
    }

    /// 交头脑的一个事件。
    pub fn brain(&self, thought: Thought) {
        self.shared.inbox.send(Msg::Brain(thought));
    }

    /// 交人的控制。
    pub fn control(&self, control: Control) {
        self.shared.inbox.send(Msg::Control(control));
    }

    /// 声音已经有了的一句（施工 LV-12）：不再合成，排在这一轮已经交来的文字句子后面，其余和合成好的句子一样（场控决定什么时候
    /// 播、压低、打断）。那一轮已经被打断、结束了的不播，记一笔，文字不空的告诉头脑没说出来。
    pub fn voice(&self, round: u64, text: String, clip: Clip) {
        self.shared.inbox.send(Msg::Voice { round, text, clip });
    }

    /// 换一份念之前的禁词（施工 LV-14）：带了词表里的词的句子不念、不上字幕；空的就是不过滤。
    pub fn banned(&self, words: Vec<String>) {
        self.shared.inbox.send(Msg::Banned(words));
    }

    /// 文字参与者来了一条（施工 LV-9）：心脏把它记进行号的本子（说话人是 `from`）、交给「对谁说」和场控。`id` 由调用者定，
    /// 不能和头脑 [`crate::Brain::record`] 交回的行号撞。场上空了引擎才请头脑写它（[`crate::Brain::invite`]，施工 LV-70）；
    /// 主人的（`Kind::Owner`）不请，宿主一到就写。
    pub fn write(&self, written: Written) {
        self.shared.inbox.send(Msg::Written(written));
    }

    /// 宿主报这个单位有话可播了（施工 LV-37）：场控把它算作「好了」，轮到它就开轮。
    pub fn ready(&self, id: &str) {
        self.shared.inbox.send(Msg::Ready { id: id.to_string() });
    }

    /// 宿主撤掉一个还没开轮的单位（施工 LV-37）：场控从队里拿掉，排在它后面的不再等它。
    pub fn withdraw(&self, id: &str) {
        self.shared.inbox.send(Msg::Withdraw { id: id.to_string() });
    }

    /// 宿主建一个不对应新文字的单位（后续，施工 LV-37）：排在它那一类的队尾，之后照样报好、撤掉。
    pub fn follow(&self, id: &str, kind: Kind) {
        self.shared.inbox.send(Msg::Follow {
            id: id.to_string(),
            kind,
        });
    }

    /// 往耳朵的花名册里登记一个人（施工 LV-5：试用包的 `miyu talk enroll`）：`voice` 是声纹向量，同名的换成新的
    /// （`voice_hear::Roster::enroll`）。耳朵在下一块声音以前登记；这里交一块空的声音叫醒它。
    pub fn enroll(&self, name: &str, voice: Vec<f32>) {
        self.roster(Enroll::Add(name.to_string(), voice));
    }

    /// 给登记的人改名（施工 LV-33，`voice_hear::Roster::rename`）：声纹不变，之后他说的话记成新的名字。
    pub fn rename(&self, from: &str, to: &str) {
        self.roster(Enroll::Rename(from.to_string(), to.to_string()));
    }

    /// 忘掉登记的人的名字（施工 LV-33，`voice_hear::Roster::forget`）：之后他说的话照没登记的人认。
    pub fn forget(&self, name: &str) {
        self.roster(Enroll::Forget(name.to_string()));
    }

    fn roster(&self, change: Enroll) {
        self.shared
            .enrolls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(change);
        self.shared.audio.send(Vec::new());
    }
}

impl Engine {
    /// 起五个线程（耳朵、认字、合成、嘴、心脏）。
    ///
    /// # Errors
    ///
    /// 起不了线程（已经起了的都收回来）。
    pub fn start<V, E>(parts: Parts<V, E>) -> std::io::Result<Engine>
    where
        V: Vad + Send + 'static,
        E: Embedder + Send + 'static,
    {
        let shared = Arc::new(Shared::new(parts.mouth, parts.config.pieces_max));
        let heart = Heart::new(
            parts.config,
            parts.brain,
            Arc::new(Gated(Arc::clone(&shared))),
            parts.log,
            parts.speakable,
        );
        let mut engine = Engine {
            shared: Arc::clone(&shared),
            threads: Vec::new(),
        };
        let (hearer, mut recognizer, mut synthesizer) =
            (parts.hearer, parts.recognizer, parts.synthesizer);
        let jobs: Vec<(&str, Work)> = vec![
            (
                "voice-ear",
                Box::new(move |shared: &Shared| ear(shared, hearer)),
            ),
            (
                "voice-recognize",
                Box::new(move |shared: &Shared| {
                    while let Got::Item((piece, audio)) = next(&shared.recognize) {
                        let result = recognizer.transcribe(&audio);
                        shared.inbox.send(Msg::Transcribed { piece, result });
                    }
                }),
            ),
            (
                "voice-synthesize",
                Box::new(move |shared: &Shared| {
                    while let Got::Item((round, id, text)) = next(&shared.synth) {
                        let result = synthesizer.synthesize(&text);
                        shared.inbox.send(Msg::Synthesized { round, id, result });
                    }
                }),
            ),
            ("voice-mouth", Box::new(mouth)),
            (
                "voice-heart",
                Box::new(move |shared: &Shared| beat(shared, heart)),
            ),
        ];
        for (name, job) in jobs {
            let shared = Arc::clone(&shared);
            let spawned = std::thread::Builder::new()
                .name(name.to_string())
                .spawn(move || job(&shared));
            match spawned {
                Ok(thread) => engine.threads.push(thread),
                Err(error) => {
                    engine.close();
                    return Err(error);
                }
            }
        }
        Ok(engine)
    }

    /// 往引擎里交东西的把手。
    #[must_use]
    pub fn handle(&self) -> Handle {
        Handle {
            shared: Arc::clone(&self.shared),
        }
    }

    /// 停下：关掉所有队列，叫嘴停，等所有线程退出，交回收回了几个线程。正在认字、合成的那一下要等它做完。
    #[must_use = "交回的是收回了几个线程"]
    pub fn shutdown(mut self) -> usize {
        self.close()
    }

    fn close(&mut self) -> usize {
        if self.threads.is_empty() {
            return 0;
        }
        self.shared.close();
        self.shared.mouth.stop();
        let mut joined = 0;
        for thread in self.threads.drain(..) {
            if thread.join().is_ok() {
                joined += 1;
            }
        }
        joined
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.close();
    }
}

/// 取下一件，一直等；关了交回 [`Got::Closed`]。
fn next<T>(queue: &Bounded<T>) -> Got<T> {
    loop {
        match queue.recv(None) {
            Got::Timeout => {}
            got => return got,
        }
    }
}

/// 耳朵：收声音交给 `Hearer`，把听到的换成心脏的消息。采样位置 0 对应头一块声音到的时候往前推这一块的时长；片段的起止和
/// 开口、停顿、接着说、结束的时刻都照这个起点换成毫秒（施工 LV-6）。
fn ear<V: Vad, E: Embedder>(shared: &Shared, mut hearer: Hearer<V, E>) {
    let mut origin = None;
    while let Got::Item(block) = next(&shared.audio) {
        let enrolls = std::mem::take(
            &mut *shared
                .enrolls
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        let roster = hearer.roster_mut();
        for change in enrolls {
            match change {
                Enroll::Add(name, voice) => roster.enroll(&name, &voice),
                Enroll::Rename(from, to) => roster.rename(&from, &to),
                Enroll::Forget(name) => roster.forget(&name),
            };
        }
        let mut events = Vec::new();
        if shared.end_utterance.swap(false, Ordering::SeqCst) {
            events.extend(hearer.finish());
        }
        if !block.is_empty() {
            origin.get_or_insert_with(|| {
                let length = u64::try_from(block.len()).unwrap_or(u64::MAX);
                shared.now().saturating_sub(samples_to_ms(length))
            });
            events.extend(hearer.feed(&block));
        }
        let origin = origin.unwrap_or(0);
        for event in events {
            shared.inbox.send(heard(event, origin));
        }
    }
}

/// 听到的一件事换成心脏的消息：采样位置换成毫秒，`origin` 是采样位置 0 对应的毫秒数（和心脏的钟同一个起点）。
fn heard(event: voice_hear::Event, origin: u64) -> Msg {
    let ms = |at: u64| origin.saturating_add(samples_to_ms(at));
    match event {
        voice_hear::Event::Onset { at } => Msg::Onset { at: ms(at) },
        voice_hear::Event::Pause { at } => Msg::Pause { at: ms(at) },
        voice_hear::Event::Resume { at } => Msg::Resume { at: ms(at) },
        voice_hear::Event::Quiet { at } => Msg::Quiet { at: ms(at) },
        voice_hear::Event::Piece(piece) => Msg::Piece(Piece::from_hear(piece, origin)),
    }
}

/// 嘴：一次播一段。停下以前排的不播；开始播、播完、被停、出错都交回心脏。
fn mouth(shared: &Shared) {
    while let Got::Item((id, clip, stops)) = next(&shared.play) {
        if !shared.gate.arm(stops) {
            shared.inbox.send(Msg::Mouth(Spoken::Stopped { id }));
            continue;
        }
        shared.inbox.send(Msg::Mouth(Spoken::Started { id }));
        let played = shared.mouth.play(&clip);
        shared.gate.disarm();
        let spoken = match played {
            Played::Finished => Spoken::Ended { id },
            Played::Stopped => Spoken::Stopped { id },
            Played::Failed(error) => Spoken::Failed { id, error },
        };
        shared.inbox.send(Msg::Mouth(spoken));
    }
}

/// 心脏的线程：收消息、到点醒，把心脏交回的活分给别的线程；顺手把各个队列丢了几件记下来。
fn beat(shared: &Shared, mut heart: Heart) {
    loop {
        let stale = shared.gate.stale();
        if stale {
            shared.mouth.stop();
        }
        let now = shared.now();
        let mut wait = heart
            .deadline()
            .map(|at| Duration::from_millis(at.saturating_sub(now)));
        if stale {
            wait = Some(wait.map_or(RESTOP, |wait| wait.min(RESTOP)));
        }
        let msg = match shared.inbox.recv(wait) {
            Got::Item(msg) => msg,
            Got::Timeout => Msg::Tick,
            Got::Closed => return,
        };
        for job in heart.step(shared.now(), msg) {
            dispatch(shared, job);
        }
        heart.lost(Lost::Audio, shared.audio.take_dropped());
        heart.lost(Lost::Inbox, shared.inbox.take_dropped());
        heart.lost(Lost::Recognize, shared.recognize.take_dropped());
        heart.lost(Lost::Synthesize, shared.synth.take_dropped());
        heart.lost(Lost::Play, shared.play.take_dropped());
    }
}

fn dispatch(shared: &Shared, job: Job) {
    match job {
        Job::Recognize { piece, audio } => {
            shared.recognize.send((piece, audio));
        }
        Job::Synthesize { round, id, text } => {
            shared.synth.send((round, id, text));
        }
        Job::Forget { round } => shared.synth.retain(|(of, _, _)| *of != round),
        Job::Play { id, clip, stops } => {
            shared.play.send((id, clip, stops));
        }
        Job::EndUtterance => {
            shared.end_utterance.store(true, Ordering::SeqCst);
            shared.audio.send(Vec::new());
        }
    }
}
