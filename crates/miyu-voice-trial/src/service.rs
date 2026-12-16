//! 跑着的试用包（施工 LV-5）：核心照清单带 `serve` 拉起。起来以后下模型、建听的那一套（Silero 人声检测、声纹提取、
//! 花名册），开会话（[`crate::desk`]），起对话引擎（`voice_engine::Engine`），一直收音交给它。
//!
//! 给自己的命令行用的方法（不上总线）：`talk`（「对它说」的开关）、`stop`（让它停）、`status`、`enroll`（登记声纹）、
//! `microphones`（配置页的下拉）。AI 的工具 `stay_silent` 只在这个场所里给（场所插件），调了以后这一轮结束、什么都不说，
//! 引擎看到这一轮一句话都没有出，就算「它选择不说」。
//!
//! 不发系统通知（不调 `notice.post`），不放提示音（不用 `voice_common::chime`）。
//!
//! 总线上的 `conversation`（施工 LV-9，`conversation.rs`）：`scene`、`write`、`status`，引擎起来以后才登记（`bus.list` 的
//! `ready` 照它）。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use miyu_ext::{Core, Extension, Method, MethodError, Reply, Tool};
use serde_json::{Value, json};
use voice_common::speaker::Speaker;
use voice_engine::{Control, Engine, EngineConfig, Handle, Parts};
use voice_hear::sherpa::{Silero, Speaker as Voiceprint};
use voice_hear::{Embedder, Hearer, NAME_MAX, RATE, Roster};

use crate::capture::{self, TAP_MAX, Tap};
use crate::desk::{Desk, PLUGIN, QUEUE_MAX, Shared, TalkBrain, Work};
use crate::journal::{EngineLog, Journal};
use crate::models::Models;
use crate::notify::Notifier;
use crate::parts::{self, SpeakerMouth, Stt, Tts};
use crate::people::People;
use crate::settings::Settings;
use crate::words;

/// 静多久算一句说完（Silero 的 `min_silence_duration`，秒）：同 LV-1 回放工具的默认。
const VAD_SILENCE: f32 = 0.6;
/// 登记声纹：从麦克风录多久，最多等多久。
const ENROLL_WAIT: Duration = Duration::from_secs(15);
/// 登记声纹：至少要多长的声音（1 秒）。
const ENROLL_MIN: usize = RATE;

/// 跑着的试用包。
pub struct Service {
    cache: PathBuf,
    settings: Mutex<Settings>,
    people: Mutex<People>,
    shared: Arc<Shared>,
    journal: Arc<Journal>,
    tap: Tap,
    /// 「对它说」现在是开还是关（最后一次按的）。
    address: AtomicBool,
    /// 最近一次切换交给引擎的「普通的文字要离 AI 上次说完多久」（毫秒，施工 LV-17）；没给的是宿主的默认值。
    plain_after: AtomicU64,
    /// 最近一次切换交给引擎的「一轮最多说多久」（毫秒，施工 LV-23）；没有闸是 0。
    speak_max: AtomicU64,
    quit: Arc<AtomicBool>,
    engine: Mutex<Option<Engine>>,
    handle: OnceLock<Handle>,
    /// 往调核心的那一头排事（施工 LV-9：场景、文字的行）。
    work: OnceLock<SyncSender<Work>>,
    /// 给场景的调用方推字幕用的事件。
    notifier: Arc<Notifier>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Service {
    /// `cache` 是这个包的缓存目录，`state` 是状态目录（花名册、记录放这里）。
    #[must_use]
    pub fn new(cache: PathBuf, state: Option<&Path>) -> Arc<Service> {
        let journal = Arc::new(Journal::new(state));
        let shared = Arc::new(Shared::default());
        Arc::new(Service {
            people: Mutex::new(People::load(state)),
            cache,
            settings: Mutex::new(Settings::default()),
            notifier: Arc::new(Notifier::new(Arc::clone(&shared))),
            shared,
            journal,
            tap: Arc::default(),
            address: AtomicBool::new(false),
            plain_after: AtomicU64::new(conversation::plain_after_default()),
            speak_max: AtomicU64::new(0),
            quit: Arc::new(AtomicBool::new(false)),
            engine: Mutex::new(None),
            handle: OnceLock::new(),
            work: OnceLock::new(),
        })
    }

    /// 登记方法、工具、事件。
    pub fn register(self: &Arc<Service>, ext: &mut Extension) {
        let service = Arc::clone(self);
        ext.method_with(Method::new("talk"), move |params, _, _| {
            service.switch(params)
        });
        let service = Arc::clone(self);
        ext.method_with(Method::new("stop"), move |_, _, _| {
            service.control(Control::Hush)?;
            Ok(json!({"stopped": true}))
        });
        let service = Arc::clone(self);
        ext.method_with(Method::new("status"), move |_, _, _| Ok(service.status()));
        let service = Arc::clone(self);
        ext.method_with(
            Method::new("enroll").timeout_ms(40_000),
            move |params, _, _| service.enroll(params),
        );
        ext.method_with(Method::new("microphones"), |_, _, core| {
            Ok(voice_common::mic::choices(&core.language()))
        });
        self.register_conversation(ext);
        let journal = Arc::clone(&self.journal);
        ext.tool(stay_silent(), move |_, call| {
            journal.note("stay_silent", json!({"session": call.session()}));
            Reply::blocks(Vec::new()).end_turn()
        });
        let shared = Arc::clone(&self.shared);
        let service = Arc::clone(self);
        ext.on("event", move |params, core| {
            let session = params["session"].as_str().unwrap_or_default();
            let (thoughts, voices) = {
                let mut turns = lock(&shared.turns);
                let thoughts = turns.event(session, &params["event"]);
                (thoughts, turns.take_voices())
            };
            for thought in thoughts {
                shared.think(thought);
            }
            // 朗读工具交出的语音（施工 LV-12）：就在这里取回、解好再交给引擎，所以排在这一轮后面的事件（结束）前头。
            for sent in voices {
                service.voice(core, session, sent);
            }
            Value::Null
        });
    }

    /// 朗读工具交出的一段语音：取回、解好，作为那一轮的一句交给引擎；取不回、解不了的不播，记一笔原因码。
    fn voice(&self, core: &Core, session: &str, sent: crate::turns::Sent) {
        let Some(handle) = self.handle.get() else {
            return;
        };
        match parts::fetch_voice(core, session, &sent.blob) {
            Ok(clip) => {
                self.journal.note(
                    "voice",
                    json!({"round": sent.round, "ms": clip.duration, "chars": sent.text.chars().count()}),
                );
                handle.voice(sent.round, sent.text, clip);
            }
            Err((reason, detail)) => {
                self.journal.note(
                    "voice",
                    json!({"round": sent.round, "code": reason, "why": detail}),
                );
            }
        }
    }

    /// 起来以后：读配置、查测试的麦克风、下模型、开会话、起引擎、收音。起不来的说一声，留着不动（方法照常回）。
    pub fn start(self: &Arc<Service>, core: &Core) {
        let settings = Settings::from_config(&core.config());
        *lock(&self.settings) = settings.clone();
        let test = match capture::TestMic::from_env() {
            Ok(test) => test,
            Err(why) => {
                eprintln!("miyu-voice-trial: {why}");
                std::process::exit(miyu_ext::EXIT_CONFIG);
            }
        };
        if let Err(why) = self.start_engine(core, &settings) {
            eprintln!("miyu-voice-trial: {why}");
            self.journal.note("start", json!({"error": why}));
            return;
        }
        let (Some(handle), service) = (self.handle.get().cloned(), Arc::clone(self)) else {
            return;
        };
        let device = settings.microphone;
        std::thread::spawn(move || {
            capture::run(test, &device, &handle, &service.tap, &service.quit);
        });
    }

    fn start_engine(&self, core: &Core, settings: &Settings) -> Result<(), String> {
        let models = Models::in_cache(&self.cache);
        models.ensure()?;
        let people = lock(&self.people).clone();
        *lock(&self.shared.owner) = people.owner(&settings.owner_voice);
        let (work, queue) = sync_channel(QUEUE_MAX);
        let _ = work.try_send(Work::Open);
        let _ = self.work.set(work.clone());
        let desk = Desk::new(
            core.clone(),
            Arc::clone(&self.shared),
            Arc::clone(&self.journal),
            settings.persona.clone(),
            settings.preset.clone(),
        );
        std::thread::spawn(move || desk.run(&queue));
        let path = |path: PathBuf| path.to_string_lossy().into_owned();
        let vad = Silero::new(&path(models.vad()), VAD_SILENCE).map_err(|why| why.to_string())?;
        let embedder =
            Voiceprint::new(&path(models.speaker()), 1).map_err(|why| why.to_string())?;
        let mut roster = Roster::new();
        for (name, voice) in people.list() {
            roster.enroll(name, voice);
        }
        let parts = Parts {
            hearer: Hearer::new(vad, embedder, voice_hear::Config::default(), roster),
            recognizer: Box::new(Stt(core.clone())),
            brain: Box::new(TalkBrain::new(work, Arc::clone(&self.journal))),
            synthesizer: Box::new(Tts {
                core: core.clone(),
                shared: Arc::clone(&self.shared),
            }),
            mouth: Arc::new(SpeakerMouth(Speaker::default())),
            log: Box::new(EngineLog(
                Arc::clone(&self.journal),
                Arc::clone(&self.notifier),
            )),
            speakable: Box::new(parts::speakable),
            config: EngineConfig {
                names: settings.names.clone(),
                ..EngineConfig::default()
            },
        };
        let engine = Engine::start(parts).map_err(|error| error.to_string())?;
        let handle = engine.handle();
        let sink = handle.clone();
        let _ = self
            .shared
            .sink
            .set(Box::new(move |thought| sink.brain(thought)));
        let unban = handle.clone();
        let _ = self
            .shared
            .unban
            .set(Box::new(move || unban.banned(Vec::new())));
        let _ = self.handle.set(handle);
        *lock(&self.engine) = Some(engine);
        let (notifier, journal, pusher) = (
            Arc::clone(&self.notifier),
            Arc::clone(&self.journal),
            core.clone(),
        );
        std::thread::spawn(move || notifier.run(&pusher, &journal));
        if let Err(error) = core.enable_methods(&conversation::METHODS) {
            self.journal
                .note("start", json!({"enable_methods": error.to_string()}));
        }
        self.journal
            .note("started", json!({"names": settings.names}));
        Ok(())
    }

    fn handle(&self) -> Result<&Handle, MethodError> {
        self.handle
            .get()
            .ok_or_else(|| MethodError::new("not_ready", "The voice engine is not running."))
    }

    fn control(&self, control: Control) -> Result<(), MethodError> {
        self.handle()?.control(control);
        self.journal
            .note("control", json!({"control": format!("{control:?}")}));
        Ok(())
    }

    /// `talk {to: on|off|toggle}`：「对它说」的开关，交回现在开没开。
    fn switch(&self, params: &Value) -> Result<Value, MethodError> {
        let now = self.address.load(Ordering::SeqCst);
        let on = match params["to"].as_str() {
            None | Some("toggle") => !now,
            Some("on") => true,
            Some("off") => false,
            Some(other) => {
                return Err(MethodError::new(
                    "bad_params",
                    format!("Unknown switch {other}."),
                ));
            }
        };
        self.control(Control::Address(on))?;
        self.address.store(on, Ordering::SeqCst);
        Ok(json!({"on": on}))
    }

    /// 现在的状态：开关、花名册里有谁、会话编号、最近几条记录。
    fn status(&self) -> Value {
        let owner = lock(&self.shared.owner).clone();
        let people: Vec<Value> = lock(&self.people)
            .list()
            .iter()
            .map(|(name, _)| json!({"name": name, "owner": owner.as_deref() == Some(name)}))
            .collect();
        json!({
            "on": self.address.load(Ordering::SeqCst),
            "running": self.handle.get().is_some(),
            "people": people,
            "session": lock(&self.shared.session).clone(),
            "scene": lock(&self.shared.scene).as_ref().map(|scene| scene.venue.clone()),
            "recent": self.journal.recent(),
        })
    }

    /// `enroll {name, wav?}`：登记一个人的声音。不写 `wav` 的从麦克风录 10 秒。只存声纹的数值，不存录音。
    fn enroll(&self, params: &Value) -> Result<Value, MethodError> {
        let bad = |why: &str| MethodError::new("bad_params", why);
        let name = params["name"]
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .ok_or_else(|| bad("Give a name."))?;
        // `#编号` 和 `?` 是引擎给没登记的人的写法，登记的名字不能和它们混。
        if name.chars().count() > NAME_MAX
            || name.starts_with('#')
            || name.ends_with('?')
            || name.ends_with('？')
        {
            return Err(bad(
                "Give a name of at most 64 characters, not starting with # or ending with ?.",
            ));
        }
        let handle = self.handle()?.clone();
        let audio = match params["wav"].as_str() {
            Some(path) => capture::read_test_wav(path).map_err(|why| bad(&why))?,
            None => self.record(),
        };
        if audio.len() < ENROLL_MIN {
            return Err(bad("The voice is shorter than one second."));
        }
        // 太长的取中间 10 秒（声纹模型按最长的输入分配内存）。
        let skip = audio.len().saturating_sub(TAP_MAX) / 2;
        let middle = &audio[skip..audio.len().min(skip + TAP_MAX)];
        let model = Models::in_cache(&self.cache).speaker();
        let mut embedder = Voiceprint::new(&model.to_string_lossy(), 1)
            .map_err(|why| MethodError::new("not_ready", why.to_string()))?;
        let voice = embedder
            .embed(middle)
            .ok_or_else(|| bad("No voiceprint could be taken from this audio."))?;
        let mut people = lock(&self.people);
        let added = people
            .enroll(name, voice.clone())
            .map_err(|why| MethodError::new("io", why))?;
        if !added {
            return Err(bad("The roster is full."));
        }
        let owner = people.owner(&lock(&self.settings).owner_voice);
        drop(people);
        handle.enroll(name, voice);
        let is_owner = owner.as_deref() == Some(name);
        *lock(&self.shared.owner) = owner;
        self.journal.note(
            "enrolled",
            json!({"name": name, "owner": is_owner, "ms": middle.len() * 1000 / RATE}),
        );
        Ok(json!({"name": name, "owner": is_owner, "ms": middle.len() * 1000 / RATE}))
    }

    /// 从麦克风（或者测试的麦克风）录 10 秒：收音的线程往 `tap` 里抄。
    fn record(&self) -> Vec<f32> {
        *lock(&self.tap) = Some(Vec::new());
        let began = Instant::now();
        while began.elapsed() < ENROLL_WAIT {
            if lock(&self.tap)
                .as_ref()
                .is_some_and(|got| got.len() >= TAP_MAX)
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        lock(&self.tap).take().unwrap_or_default()
    }
}

/// 工具 `stay_silent` 的规格：没有参数；只给群（这个包的场所是群），再由场所插件收到 `talk:local`。
fn stay_silent() -> Tool {
    Tool::new("stay_silent", words::STAY_SILENT)
        .schema(json!({"type": "object", "properties": {}}))
        .access("venue")
        .venues(&["group"])
        .plugin(PLUGIN)
        .display_name(json!({"zh": "这一轮不说", "en": "Stay silent", "ja": "今回は話さない"}))
}

mod conversation;
#[cfg(test)]
mod tests;
