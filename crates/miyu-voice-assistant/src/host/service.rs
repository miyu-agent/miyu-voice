//! 跑着的宿主（施工 LV-5；LV-55 起在语音助手里）：起来以后下模型、建听的那一套（Silero 人声检测、声纹提取、花名册），开会话
//! （`crate::host::desk`），起对话引擎（`voice_engine::Engine`），交给它的声音由语音助手经 [`Service::feed`] 交来（端到端测试的
//! 录音由这里自己喂）。
//!
//! 登记的方法（不上总线）：`stop`（让它停）、`status`；宿主自己的测试另有 `talk`（「对它说」的开关）、`microphones`
//! （[`Options::own_methods`]）。认识的人的方法（`people.*`，页面和命令行都用，施工 LV-33）在 `crate::host::known`。AI 的工具
//! `stay_silent` 只在开了场所插件的场所里给，调了以后这一轮结束、什么都不说，引擎看到这一轮一句话都没有出，就算「它选择不说」。
//!
//! 系统通知、提示音由语音助手管（[`Service::listen`]、[`Service::hitches`] 交回去的）。
//!
//! 总线上的 `conversation`（施工 LV-9，`conversation.rs`）：`scene`、`write`、`status`，引擎起来以后才登记（`bus.list` 的
//! `ready` 照它）。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use miyu_ext::{Core, Extension, Method, MethodError, Reply, Tool};
use serde_json::{Value, json};
use voice_engine::{Control, Engine, EngineConfig, Handle, Parts};
use voice_hear::sherpa::{Silero, Speaker as Voiceprint};
use voice_hear::{Embedder, Hearer, Roster, Vad};

use crate::host::capture::{self, Tap};
use crate::host::desk::{Desk, QUEUE_MAX, Shared, TalkBrain, Work};
use crate::host::journal::{EngineLog, Journal};
use crate::host::known::{Ear, Known, Tools};
use crate::host::mic::MicStatus;
use crate::host::model::{SessionModel, unavailable_text};
use crate::host::models::Models;
use crate::host::notify::Notifier;
use crate::host::parts::{self, SpeakerMouth, Stt, Tts};
use crate::host::people::People;
use crate::host::settings::Settings;
use crate::host::words;

use crate::host::writing::{Do, In};
pub use api::Options;

/// 静多久算一句说完（Silero 的 `min_silence_duration`，秒）：同 LV-1 回放工具的默认。
const VAD_SILENCE: f32 = 0.6;

/// 跑着的试用包。
pub struct Service {
    cache: PathBuf,
    settings: Mutex<Settings>,
    /// 认识的人和登记（施工 LV-33）。
    known: Arc<Known>,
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
    /// 麦克风的状态（施工 LV-47 丁）。
    mic: Arc<MicStatus>,
    /// 谁在用这个宿主、怎么用（施工 LV-55：试用包，或者语音助手）。
    options: Options,
    /// 会话推来的每一条事件另交给它（施工 LV-55：语音助手看这一轮出没出错）。
    events: OnceLock<EventHook>,
}

/// 会话推来的事件另交给的那一个：会话编号、事件。
pub type EventHook = Box<dyn Fn(&str, &Value) + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Service {
    /// `cache` 是这个包的缓存目录，`state` 是状态目录（花名册、记录放这里），`options` 是谁在用它（施工 LV-55）。
    #[must_use]
    pub fn new(cache: PathBuf, state: Option<&Path>, options: Options) -> Arc<Service> {
        let journal = Arc::new(Journal::new(state));
        let shared = Arc::new(Shared {
            home: options.home.clone(),
            model: SessionModel::new(&options.prefix, state, Arc::clone(&journal)),
            ..Shared::default()
        });
        let tap: Tap = Arc::default();
        let known = Known::new(
            People::load(state),
            Arc::clone(&tap),
            tools(Models::in_cache(&cache)),
            Arc::clone(&shared),
        );
        Arc::new(Service {
            known,
            cache,
            settings: Mutex::new(Settings::default()),
            notifier: Arc::new(Notifier::new(Arc::clone(&shared))),
            shared,
            journal,
            tap,
            address: AtomicBool::new(false),
            plain_after: AtomicU64::new(conversation::plain_after_default()),
            speak_max: AtomicU64::new(0),
            quit: Arc::new(AtomicBool::new(false)),
            engine: Mutex::new(None),
            handle: OnceLock::new(),
            work: OnceLock::new(),
            mic: Arc::default(),
            options,
            events: OnceLock::new(),
        })
    }

    /// 登记方法、工具、事件。
    pub fn register(self: &Arc<Service>, ext: &mut Extension) {
        if self.options.own_methods {
            let service = Arc::clone(self);
            ext.method_with(Method::new("talk"), move |params, _, _| {
                service.switch(params)
            });
            ext.method_with(Method::new("microphones"), |_, _, core| {
                Ok(voice_common::mic::choices(&core.language()))
            });
        }
        let service = Arc::clone(self);
        ext.method_with(Method::new("stop"), move |_, _, _| {
            service.hush()?;
            Ok(json!({"stopped": true}))
        });
        let service = Arc::clone(self);
        ext.method_with(Method::new("status"), move |_, _, core| {
            Ok(service.status(core))
        });
        self.known.register(ext);
        self.register_conversation(ext);
        let journal = Arc::clone(&self.journal);
        ext.tool(
            stay_silent(&self.options.home.silent_plugin),
            move |_, call| {
                journal.note("stay_silent", json!({"session": call.session()}));
                Reply::blocks(Vec::new()).end_turn()
            },
        );
        let service = Arc::clone(self);
        ext.on("event", move |params, core| {
            let session = params["session"].as_str().unwrap_or_default().to_string();
            if let Some(hook) = service.events.get() {
                hook(&session, &params["event"]);
            }
            let input = In::Event {
                session,
                event: params["event"].clone(),
            };
            let core_todos = service.shared.input(crate::host::desk::now_ms(), input);
            service.carry(core, core_todos);
            Value::Null
        });
    }

    /// 推送的线程上交回的调核心的事：朗读工具的语音（施工 LV-12）就在这里取回、解好再交回去（所以排在这一轮后面的事件
    /// 前头）；别的排给调核心的那一头。
    fn carry(&self, core: &Core, todos: Vec<Do>) {
        let mut rest = Vec::new();
        let mut todos: std::collections::VecDeque<Do> = todos.into();
        while let Some(todo) = todos.pop_front() {
            let Do::Fetch {
                job,
                session,
                blob,
                text,
            } = todo
            else {
                rest.push(todo);
                continue;
            };
            match parts::fetch_voice(core, &session, &blob) {
                Ok(clip) => {
                    self.journal.note(
                        "voice",
                        json!({"job": job, "ms": clip.duration, "chars": text.chars().count()}),
                    );
                    let more = self
                        .shared
                        .input(crate::host::desk::now_ms(), In::Voice { job, text, clip });
                    todos.extend(more);
                }
                Err((reason, detail)) => {
                    self.journal
                        .note("voice", json!({"job": job, "code": reason, "why": detail}));
                }
            }
        }
        self.shared.queue(rest);
    }

    /// 「让它停」：先在在写的回答里全部收掉（之后推来的都对不上、不会再报好），再交引擎（场控清队、打断正在播的）。两样拿着
    /// 在写的回答的锁做：中间交来的文字不会夹在当中（场控清掉了、宿主还等着它来请，施工 LV-70）。
    ///
    /// # Errors
    ///
    /// 引擎还没起来：`not_ready`。
    pub fn hush(&self) -> Result<(), MethodError> {
        self.handle()?;
        self.shared.hushes.fetch_add(1, Ordering::SeqCst);
        let core_todos = {
            let mut writing = lock(&self.shared.writing);
            let todos = writing.handle(crate::host::desk::now_ms(), In::Hush);
            let core_todos = self.shared.apply(todos);
            self.control(Control::Hush)?;
            core_todos
        };
        self.shared.queue(core_todos);
        Ok(())
    }

    /// 让它停过几次（按键、命令、说出来的）。
    #[must_use]
    pub fn hushes(&self) -> u64 {
        self.shared.hushes.load(Ordering::SeqCst)
    }

    /// 起来以后：读配置、查测试的麦克风、下模型、开会话、起引擎、收音。起不来的说一声，留着不动（方法照常回）。
    pub fn start(self: &Arc<Service>, core: &Core) {
        let settings = Settings::from_config_in(&core.config(), &self.options.prefix);
        *lock(&self.settings) = settings.clone();
        // 以前的 people.json 头一回读进来：照以前的设置「主人的声音」标出主人（施工 LV-33 甲，只做一次）。
        match self.known.migrate(&settings.owner_voice) {
            Ok(Some(owners)) => self.journal.note("people", json!({"migrated": owners})),
            Ok(None) => {}
            Err(why) => self.journal.note("people", json!({"migrate_error": why})),
        }
        let test = match capture::TestMic::from_env() {
            Ok(test) => test,
            Err(why) => {
                eprintln!("miyu-voice-assistant: {why}");
                std::process::exit(miyu_ext::EXIT_CONFIG);
            }
        };
        // 先拿麦克风（施工 LV-47 丁）：加载模型要二十秒左右，这段时间麦克风不空着；引擎起来以前收到的声音丢掉。收音由调用的一方
        // 自己做的（语音助手，施工 LV-55）不起这个线程，经 [`Service::feed`] 交来。
        let (service, device) = (Arc::clone(self), settings.microphone.clone());
        std::thread::spawn(move || {
            if !service.options.capture {
                return;
            }
            capture::run(
                test,
                &device,
                &service.handle,
                &service.tap,
                &service.quit,
                &service.mic,
            );
        });
        if let Err(why) = self.start_engine(core, &settings) {
            eprintln!("miyu-voice-assistant: {why}");
            self.journal.note("start", json!({"error": why}));
        }
    }

    fn start_engine(&self, core: &Core, settings: &Settings) -> Result<(), String> {
        let models = Models::in_cache(&self.cache);
        models.ensure()?;
        let people = self.known.people();
        let (work, queue) = sync_channel(QUEUE_MAX);
        let _ = work.try_send(Work::Open);
        let _ = self.work.set(work.clone());
        let _ = self.shared.work.set(work.clone());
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
        for person in &people {
            roster.enroll(&person.name, &person.voice);
        }
        let parts = Parts {
            hearer: Hearer::new(vad, embedder, voice_hear::Config::default(), roster),
            recognizer: Box::new(Stt(core.clone(), Arc::clone(&self.shared))),
            brain: Box::new(TalkBrain::new(
                work.clone(),
                Arc::clone(&self.journal),
                Arc::clone(&self.shared),
            )),
            synthesizer: Box::new(Tts {
                core: core.clone(),
                shared: Arc::clone(&self.shared),
            }),
            mouth: Arc::new(SpeakerMouth(self.options.speaker.clone())),
            log: Box::new(EngineLog::new(
                Arc::clone(&self.journal),
                Arc::clone(&self.notifier),
                Some(work),
            )),
            speakable: Box::new(parts::speakable),
            config: engine_config(settings),
        };
        let engine = Engine::start(parts).map_err(|error| error.to_string())?;
        let handle = engine.handle();
        let _ = self.shared.engine.set(Box::new(handle.clone()));
        let notifier = Arc::clone(&self.notifier);
        let _ = self
            .shared
            .notice
            .set(Box::new(move |event| notifier.push(event)));
        let unban = handle.clone();
        let _ = self.shared.unban.set(Box::new(move || {
            unban.banned(Vec::new());
            unban.brief(false);
        }));
        self.known.attach(Arc::new(handle.clone()) as Arc<dyn Ear>);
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

    /// 交引擎一个人的控制（「对它说」、「让它停」、换会话、自己开口的两种轮），记一笔。
    ///
    /// # Errors
    ///
    /// 引擎还没起来：`not_ready`。
    pub fn control(&self, control: Control) -> Result<(), MethodError> {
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

    /// 现在的状态：开关、认识的人（同 `people.list` 的每一条）、会话编号、最近几条记录。
    fn status(&self, core: &Core) -> Value {
        let people: Vec<Value> = self
            .known
            .people()
            .iter()
            .map(crate::host::people::Person::shown)
            .collect();
        // 给人看的几行照调用的人的语言写。
        let language = core.language();
        // 选的对话模型不可用、改用了默认的才有这一格（施工 LV-65）。
        let model = self
            .shared
            .model
            .unavailable(core)
            .then(|| json!({"state": "unavailable", "text": unavailable_text(&language)}));
        json!({
            "on": self.address.load(Ordering::SeqCst),
            "running": self.handle.get().is_some(),
            "mic": self.mic.json(&language),
            "model": model,
            "people": people,
            "session": lock(&self.shared.session).clone(),
            "scene": lock(&self.shared.scene).as_ref().map(|scene| scene.venue.clone()),
            "recent": self.journal.recent(),
        })
    }
}

/// 引擎的配置：AI 的叫法照设置；普通的文字离 AI 上次说完不等（施工 LV-43：宿主的 `plain_after` 默认 0）。
fn engine_config(settings: &Settings) -> EngineConfig {
    let mut config = EngineConfig {
        names: settings.names.clone(),
        ..EngineConfig::default()
    };
    config.floor.plain_after = conversation::plain_after_default();
    config
}

/// 登记声纹用的人声检测、声纹提取：同引擎用的模型（Silero、wespeaker），每次登记另载一份。
fn tools(models: Models) -> Tools {
    Box::new(move || {
        let path = |path: PathBuf| path.to_string_lossy().into_owned();
        let vad: Box<dyn Vad + Send> =
            Box::new(Silero::new(&path(models.vad()), VAD_SILENCE).map_err(|why| why.to_string())?);
        let embedder: Box<dyn Embedder + Send> =
            Box::new(Voiceprint::new(&path(models.speaker()), 1).map_err(|why| why.to_string())?);
        Ok((vad, embedder))
    })
}

/// 工具 `stay_silent` 的规格：没有参数；给群和私聊（施工 LV-55：语音助手的场所是主人私聊），再由场所插件 `plugin` 收到宿主的
/// 场所和场景里。
fn stay_silent(plugin: &str) -> Tool {
    Tool::new("stay_silent", words::STAY_SILENT)
        .schema(json!({"type": "object", "properties": {}}))
        .access("venue")
        .venues(&["private", "group"])
        .plugin(plugin)
        .display_name(json!({"zh": "这一轮不说", "en": "Stay silent", "ja": "今回は話さない"}))
}

mod api;
mod conversation;
#[cfg(test)]
mod tests;
