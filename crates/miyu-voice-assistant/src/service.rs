//! 跑着的助手（设计 20 第九节；施工 LV-55 起换上新的对话引擎）：读配置、一直收着麦，交给对话引擎的宿主（[`crate::host`]）。
//!
//! 两种听法（设置 `listening`，施工 LV-55，主会话 12-17 定）：
//!
//! - 「叫唤醒词才听」（`wake`，默认，现有用户升级以后不变）：收到的声音先过唤醒词那一道门（[`crate::listen`]），门关着时交给引擎的
//!   是同样长的静音，引擎听不到、不认字、不记。听到唤醒词响一声、弹「在听」，唤醒词后面紧跟着说的交给引擎，同时交「对它说」开；
//!   叫醒以后 8 秒内、她答完 30 秒内（追问窗口）、她在想在说的时候门开着，这段时间里开口都算对它说的。引擎自己开口的两种轮（不确定
//!   是对谁说的、安静了很久）关着。
//! - 「一直在听、自己决定什么时候说」（`always`）：门一直开着，引擎听每一句、认人，自己决定什么时候回、什么时候不说；唤醒词算叫了
//!   它。别的包交来场景（直播）的时候，不管设置的是哪一种，都照这一种（场景结束回到设置的那一种）。
//!
//! 包装着、没停用就一直收麦（项目主人 2026-11-10 定）。`miyu listen` 开关的是对话（同喊了唤醒词；关了收掉窗口、让她停）。对话
//! 自己也会结束：叫醒了一直没开口、她答完 30 秒没再说，或者她调了 `end_conversation`（[`crate::finish`]），弹一条「对话结束」，
//! 不响（[`crate::cues`]）。
//!
//! 场景里（例如直播）不弹任何通知、不响任何提示音（施工 LV-59，项目主人定）：通知器前面装一道闸（[`Notifier::quiet_when`]），
//! 每次弹以前问宿主在不在场景里；提示音照 [`crate::cues::sound`] 的同一个判断。出错的照旧写一行后台日志。
//!
//! 配置改了当场生效（施工 VO-44）：唤醒词、门槛下一帧照新的重建（[`crate::ears`]），换了麦克风关了重开；换了人格、预设的，这一场
//! 对话完了另开一个语音会话（[`crate::choice`]）；换了对话模型的不另开会话，下一次回答就用新的（施工 LV-65）。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use miyu_ext::{Core, Method, MethodError};
use serde_json::{Map, Value, json};
use voice_common::{audio, blobs, speaker::Speaker};

use crate::capture::Switches;
use crate::choice::Choice;
use crate::cues::{self, Moment};
use crate::failure::TurnFailure;
use crate::finish;
use crate::host::home::Home;
use crate::host::service::{Options, Service as Host};
use crate::listen::RATE;
use crate::models::Models;
use crate::notify::{Notice, Notifier};
use crate::window::Window;

/// 默认的唤醒词（项目主人 2026-11-20 验收第 2 条：只留「你好你好」；原来是 Miyu 的名字的几种念法）。
pub const DEFAULT_WAKE_WORDS: [&str; 1] = ["你好你好"];
/// 配置键的前缀（同清单 `[package] prefix`）。
pub const PREFIX: &str = "voice-assistant";
/// 语音会话用的对话模型（施工 LV-65）；读它的是宿主（[`crate::host::service`]）。
pub const MODEL: &str = "voice-assistant.model";
/// 设置「直播时等多久再接话」的键（施工 LV-92）。
pub const WAIT: &str = "voice-assistant.reply_wait";
/// 场所编号：主人私聊，原来的语音会话原样接着用（施工 LV-55）。
pub const VENUE: &str = "voice:local";
/// 主人在这个平台上的身份，同清单 `[connection] owner`。
pub const OWNER: &str = "voice:owner";
/// 场所插件：`end_conversation` 挂它（只给私聊），两种听法下语音场所都开着。
pub const PLUGIN: &str = finish::PLUGIN;
/// 场所插件：`stay_silent` 挂它；「一直在听」时语音场所开着，场景里也开（「叫唤醒词才听」时语音场所不开：叫了它就答）。
pub const SILENT_PLUGIN: &str = "voice-assistant-silent";
/// 告诉她这一场是念出来的（第九节「告诉她这一轮是念出来的」）：客观写明，不指使；记在 `docs/prompt-ledger.md`。
pub const SPOKEN_FACT: &str = "This conversation is spoken: what you write is read aloud to the person, and they don't see the text.";

/// 两种听法。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Listening {
    /// 叫唤醒词才听（默认）。
    #[default]
    Wake,
    /// 一直在听，自己决定什么时候说。
    Always,
}

/// 包的配置（清单里的 `voice-assistant.*`；AI 的名字、人格、预设、麦克风宿主自己也照同样的键读）。
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// 唤醒词。
    pub wake_words: Vec<String>,
    /// 灵敏度：唤醒词判中的门槛。
    pub threshold: f32,
    /// 麦克风的设备名；空的用默认。
    pub microphone: String,
    /// 说话时可以打断 AI（默认开）：她说话时也收麦（过回声消除）；关了的她说完才听。
    pub full_duplex: bool,
    /// 语音会话用的人格、预设（施工 VO-44）。
    pub choice: Choice,
    /// 两种听法（施工 LV-55）。
    pub listening: Listening,
}

impl Settings {
    /// 照核心交来的配置读。
    #[must_use]
    pub fn from_config(config: &Map<String, Value>) -> Settings {
        let wake_words: Vec<String> = config
            .get("voice-assistant.wake_words")
            .and_then(Value::as_array)
            .map(|words| {
                words
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|word| !word.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .filter(|words: &Vec<String>| !words.is_empty())
            .unwrap_or_else(|| DEFAULT_WAKE_WORDS.map(str::to_string).to_vec());
        #[expect(clippy::cast_possible_truncation, reason = "门槛在 0 到 1 之间")]
        let threshold = config
            .get("voice-assistant.sensitivity")
            .and_then(Value::as_f64)
            .map_or(0.25, |value| value as f32);
        let listening = match config
            .get("voice-assistant.listening")
            .and_then(Value::as_str)
        {
            Some("always") => Listening::Always,
            _ => Listening::Wake,
        };
        Settings {
            wake_words,
            threshold,
            full_duplex: config
                .get("voice-assistant.full_duplex")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            microphone: config
                .get("voice-assistant.microphone")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .trim()
                .to_string(),
            choice: Choice::from_config(config),
            listening,
        }
    }
}

/// 语音助手自己的场所（交给宿主）：主人私聊 `voice:local`，只记「这一场是念出来的」那一句。
#[must_use]
pub fn home(listening: Listening) -> Home {
    Home {
        venue: VENUE.to_string(),
        owner: OWNER.to_string(),
        platform: "voice".to_string(),
        private: true,
        spoken: Some(SPOKEN_FACT.to_string()),
        silent_plugin: SILENT_PLUGIN.to_string(),
        plugins: plugins(listening),
    }
}

/// 语音场所开着的场所插件：两种听法都有 `end_conversation`，一直在听时另有 `stay_silent`。
#[must_use]
pub fn plugins(listening: Listening) -> Vec<String> {
    match listening {
        Listening::Wake => vec![PLUGIN.to_string()],
        Listening::Always => vec![PLUGIN.to_string(), SILENT_PLUGIN.to_string()],
    }
}

/// 跑着的助手。
pub struct Service {
    pub(crate) cache: PathBuf,
    /// 包的状态目录（`MIYU_STATE_DIR`）：记语音会话上一次照哪个人格、预设开的。
    pub(crate) state: Option<PathBuf>,
    pub(crate) switches: Switches,
    pub(crate) speaker: Speaker,
    pub(crate) notifier: Arc<Notifier>,
    pub(crate) settings: Mutex<Settings>,
    /// 新的对话引擎的宿主（施工 LV-55）。
    pub(crate) host: Arc<Host>,
    /// 对话的窗口（她在想在说、念完以后的追问窗口）：照引擎的字幕事件开关。
    pub(crate) window: Mutex<Window>,
    /// 现在的语音会话照哪一份人格、预设开的（还没开的是空的）。
    pub(crate) applied: Mutex<Option<Choice>>,
    /// 人格、预设改了，还没另开会话（等这一场对话完了）。
    pub(crate) reopen_session: AtomicBool,
    /// 这一轮她说了的（通知里跟着写）、这一轮出没出错。
    pub(crate) turn: Mutex<(String, TurnFailure)>,
    /// 最近交给引擎的「自己开口」开关和语音场所的插件（变了才交，[`Service::apply_listening`]）。
    pub(crate) applied_listening: Mutex<Option<bool>>,
    /// 连着的核心（起来以后才有）。
    pub(crate) core: std::sync::OnceLock<Core>,
    /// 按一下 `miyu listen` 是什么意思要看的（施工 LV-69）。
    press: press::Press,
}

impl Service {
    /// `cache` 是这个包的缓存目录，`state` 是状态目录。
    #[must_use]
    pub fn new(cache: PathBuf, state: Option<PathBuf>) -> Arc<Service> {
        Service::with_notifier(cache, state, Notifier::start())
    }

    /// 同 [`Service::new`]，通知交给 `notifier`（测试交一个不往桌面上弹的）。场景里不弹的闸在这里装上。
    fn with_notifier(cache: PathBuf, state: Option<PathBuf>, notifier: Notifier) -> Arc<Service> {
        let switches = Switches::default();
        switches.full_duplex.store(true, Ordering::SeqCst);
        // 助手放的声音（提示音、她念的话）都让回声消除旁听（施工 VO-20）。
        let speaker = Speaker::tapped(switches.played.tap());
        // 试用包的认识的人、声纹模型先搬过来（施工 LV-55）：宿主一建好就读 `people.json`。
        if let Some(state) = state.as_deref() {
            crate::migrate::files_once(state, &cache);
        }
        let host = Host::new(
            cache.clone(),
            state.as_deref(),
            Options {
                prefix: PREFIX.to_string(),
                home: home(Listening::Wake),
                speaker: speaker.clone(),
                // 端到端测试（`tools/e2e/run-talk.sh`）设了 `MIYU_TALK_TEST_MIC` 的：宿主自己把那段录音照实时喂给引擎（不开麦、
                // 不碰麦克风锁），这里不收麦、不过门。
                capture: talk_test(),
                own_methods: false,
            },
        );
        let scene = Arc::clone(&host);
        let notifier = notifier.quiet_when(move || scene.in_scene());
        Arc::new(Service {
            cache,
            state,
            switches,
            speaker,
            notifier: Arc::new(notifier),
            settings: Mutex::new(Settings::from_config(&Map::new())),
            host,
            window: Mutex::new(Window::default()),
            applied: Mutex::new(None),
            reopen_session: AtomicBool::new(false),
            turn: Mutex::new((String::new(), TurnFailure::default())),
            applied_listening: Mutex::new(None),
            core: std::sync::OnceLock::new(),
            press: press::Press::default(),
        })
    }

    /// 登记：宿主的那些（`stop`、`status`、`people.*`、总线上的 `conversation`、`stay_silent`、会话事件），自己的 `listen`、
    /// `microphones`、`end_conversation`。
    pub fn register(self: &Arc<Service>, ext: &mut miyu_ext::Extension) {
        self.host.register(ext);
        let service = Arc::clone(self);
        ext.method_with(Method::new("listen"), move |params, _, core| {
            service.switch(params, core)
        });
        // 配置页麦克风下拉的选项（施工 VO-21）。
        ext.method_with(Method::new("microphones"), |_, _, core| {
            Ok(voice_common::mic::choices(&core.language()))
        });
        // 她自己结束这一场对话（施工 VO-51）。
        let service = Arc::clone(self);
        ext.tool(finish::spec(), move |_, call| {
            service.finish(call.session())
        });
        let service = Arc::clone(self);
        self.host
            .listen(Box::new(move |event| service.staged(event)));
        let service = Arc::clone(self);
        self.host.watch(Box::new(move |session, event| {
            service.watched(session, event);
        }));
        let service = Arc::clone(self);
        self.host
            .hitches(Box::new(move |hitch| service.hitched(hitch)));
    }

    pub(crate) fn settings(&self) -> Settings {
        self.settings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// 现在照哪一种听：场景开着时一律一直听。
    pub(crate) fn always(&self) -> bool {
        self.settings().listening == Listening::Always || self.host.in_scene()
    }

    /// 窗口现在开着没有。
    pub(crate) fn window_open(&self) -> bool {
        self.window
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .open()
    }

    /// 配置变了：重读。唤醒词、门槛收麦的线程下一帧就照新的；换了麦克风的关了重开；换了听法的当场换；换了人格、预设的另开
    /// 会话，正在对话的等这一场完了。
    pub fn reload(self: &Arc<Service>, core: &Core) {
        self.notifier.set_language(&core.language());
        let settings = Settings::from_config(&core.config());
        self.switches
            .full_duplex
            .store(settings.full_duplex, Ordering::SeqCst);
        let before = std::mem::replace(
            &mut *self.settings.lock().unwrap_or_else(PoisonError::into_inner),
            settings.clone(),
        );
        if before.microphone != settings.microphone {
            self.switches.reopen.store(true, Ordering::SeqCst);
        }
        let applied = self
            .applied
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if applied.is_some_and(|applied| applied != settings.choice) {
            self.reopen_session.store(true, Ordering::SeqCst);
            self.session_between_conversations();
        }
        self.apply_listening();
    }

    /// 推来了改了的配置 `changed`：对话模型改了的当场给语音会话设上（施工 LV-65），别的照 [`Service::reload`]。
    pub fn configured(self: &Arc<Service>, changed: &Map<String, Value>, core: &Core) {
        if changed.contains_key(MODEL) {
            self.host.model_changed();
        }
        if changed.contains_key(WAIT) {
            self.host.wait_changed(core);
        }
        self.reload(core);
    }

    /// 起来以后：下唤醒词的模型，起宿主（它下自己的模型、开语音会话、起引擎），照上一次开会话的人格、预设决定要不要另开，
    /// 一直收着麦（另开线程）。
    pub fn start(self: &Arc<Service>, core: &Core) {
        let _ = self.core.set(core.clone());
        let models = Models::in_cache(&self.cache);
        if let Err(why) = models.ensure() {
            eprintln!("miyu-voice-assistant: {why}");
            return;
        }
        if let Some(state) = self.state.as_deref() {
            crate::migrate::settings_once(core, state);
        }
        self.host.start(core);
        let choice = self.settings().choice;
        let last = self.state.as_deref().map(Choice::load).unwrap_or_default();
        if choice != last {
            self.host
                .choose(choice.persona.clone(), choice.preset.clone(), true);
        }
        self.remember(choice);
        self.apply_listening();
        if !talk_test() {
            crate::service::frames::run(self, models);
        }
    }

    /// 记下语音会话照哪一份开的。
    fn remember(&self, choice: Choice) {
        if let Some(Err(why)) = self.state.as_deref().map(|dir| choice.save(dir)) {
            eprintln!("miyu-voice-assistant: {why}");
        }
        *self.applied.lock().unwrap_or_else(PoisonError::into_inner) = Some(choice);
    }

    /// 人格、预设改过、现在没在对话：另开会话。
    pub(crate) fn session_between_conversations(&self) {
        let talking = self.switches.open.load(Ordering::SeqCst) || self.window_open();
        if !talking && self.reopen_session.swap(false, Ordering::SeqCst) {
            let choice = self.settings().choice;
            self.host
                .choose(choice.persona.clone(), choice.preset.clone(), true);
            self.remember(choice);
        }
    }

    /// 照现在的听法交核心语音场所的插件（变了才交）。
    pub(crate) fn apply_listening(&self) {
        let always = self.always();
        let mut applied = self
            .applied_listening
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if *applied == Some(always) || !self.host.running() {
            return;
        }
        let listening = self.settings().listening;
        if let Some(core) = self.core.get() {
            let _ = core.call(
                "venue.plugins",
                json!({"venue": VENUE, "on": plugins(listening)}),
            );
        }
        self.host.set_plugins(plugins(listening));
        *applied = Some(always);
    }

    /// `listen {to: on|off|toggle}`（`miyu listen`、绑它的热键）：开、关对话，交回现在开没开。开了同喊了唤醒词（响一声，
    /// 等 30 秒你开口）；在对话里切一下是关：收掉窗口，她还在想、在说的让她停。一直在听、场景里没有「对话」这回事：切一下是让
    /// 正在说的停下，没在说的打开「对它说」（施工 LV-69，`press.rs`）。
    fn switch(&self, params: &Value, core: &Core) -> Result<Value, MethodError> {
        let switches = &self.switches;
        let pressed = matches!(params["to"].as_str(), None | Some("toggle")) && self.always();
        if pressed && let Some(stopped) = self.cut_in(&core.language())? {
            return Ok(stopped);
        }
        let now = !pressed && switches.open.load(Ordering::SeqCst);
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
        if on && !now {
            switches.wake.store(true, Ordering::SeqCst);
            switches.open.store(true, Ordering::SeqCst);
            self.woken(core);
            self.address(true);
            self.notifier.show(Notice::ConversationOn);
        } else if !on && now {
            switches.silenced.store(true, Ordering::SeqCst);
            switches.ended.store(true, Ordering::SeqCst);
            switches.open.store(false, Ordering::SeqCst);
            let in_turn = self
                .window
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .close();
            if in_turn || switches.speaking.load(Ordering::SeqCst) {
                let _ = self.host.hush();
            }
            self.address(false);
            self.cue(Moment::Ended);
            self.notifier.show(Notice::ConversationOff);
        }
        Ok(json!({"listening": on}))
    }

    /// 叫醒了（唤醒词、`miyu listen` 开了对话）：响一声，识别先加载模型。
    pub(crate) fn woken(&self, core: &Core) {
        let core = core.clone();
        std::thread::spawn(move || warm_up(&core));
        self.cue(Moment::Woken);
    }

    /// 响提示音：场景里一声都不响（施工 LV-59）。
    pub(crate) fn cue(&self, moment: Moment) {
        cues::play(&self.speaker, moment, self.host.in_scene());
    }

    /// 她自己结束对话（`end_conversation`，施工 VO-51）：不打断，这一轮说的照样念完，完了不开追问窗口、「对它说」关掉。不是
    /// 现在的语音会话的（另开了会话以后，旧会话在别的头里接着聊）报错、什么都不做。
    fn finish(&self, session: &str) -> miyu_ext::Reply {
        if self.host.session().as_deref() != Some(session) {
            return finish::not_listening();
        }
        self.window
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .close();
        self.switches.ended.store(true, Ordering::SeqCst);
        self.address(false);
        finish::ended()
    }
}

/// 端到端测试的「麦克风」交给宿主（`MIYU_TALK_TEST_MIC`，见宿主的 `capture.rs`）。
fn talk_test() -> bool {
    std::env::var_os("MIYU_TALK_TEST_MIC").is_some()
}

/// 叫醒的那一刻先让识别把模型加载起来：交一段 0.6 秒、几乎没声音的录音（过得了「短于 0.5 秒不认」，认不出字）。语音输入的
/// 识别在子进程里，闲了就退，叫醒以后头一句要先等它加载（施工 VO-13下实测：3 秒的话认了 2.1 秒，热的时候 0.2 秒）；你说那
/// 句话的工夫它就加载好了。没装、没起来的不管。
fn warm_up(core: &Core) {
    let hush: Vec<f32> = (0..RATE * 6 / 10)
        .map(|n| if n % 2 == 0 { 0.0001 } else { -0.0001 })
        .collect();
    let wav = audio::write_wav(&hush, u32::try_from(RATE).unwrap_or(16_000));
    if let Ok(blob) = blobs::put(core, &wav, "warm-up.wav", "audio/wav") {
        let _ = core.call(
            "bus.call",
            json!({"name": "stt", "method": "transcribe", "params": {"audio": blob}}),
        );
    }
}

mod frames;
mod press;
mod stage;
#[cfg(test)]
mod tests;
