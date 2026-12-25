//! 总线上的 `conversation`（施工 LV-9 第二节）：`scene` 把引擎切到别的包给的会话上（或者切回来），`write` 交来一条文字，
//! `status` 给直播包的面板。参数照约定检查，不对的回 `bad_params`。
//!
//! `scene` 的切换由调核心的那一头（`desk`）照先后做，这里等它做完（最多 [`SCENE_WAIT`]）；切成了再告诉引擎换了会话
//! （`Control::Scene`，施工 LV-11）：打断正在跑的一轮、以前的内容都不回了，不带「让它停」之后那 30 秒。
//! 场景给的 `plain_after_ms`（施工 LV-17）、`speak_max_ms`（施工 LV-23）施工 LV-91 起照收、照在 `status` 里回显，不再起作用：什么
//! 时候说只由 `voice-turn` 定。`status` 另报 `units`（还没有结局的文字）、`writing`（正在写的轮，0 或者 1）。

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use miyu_ext::{Core, Extension, Method, MethodError};
use serde_json::{Value, json};
use voice_engine::{Control, Patience, Written};

use super::{Service, lock};
use crate::host::desk::{SPOKEN, SceneRequest, Text, Work};
use crate::host::settings::{Settings, TALK_MS};
use crate::host::words::since::{Item, Kind};

/// 总线上的三个方法（清单 `[export] methods`）。
pub const METHODS: [&str; 3] = [
    "conversation.scene",
    "conversation.write",
    "conversation.status",
];
/// 场景里只接这个平台的场所。
pub const PLATFORM: &str = "live";
/// 等调核心的那一头切完场景最多多久（总线默认等 30 秒）。
pub const SCENE_WAIT: Duration = Duration::from_secs(20);
/// 禁词最多几个（总线约定，施工 LV-14）。
pub const BANNED_MAX: usize = voice_engine::BANNED_MAX;
/// 一个禁词最多几个字（总线约定，施工 LV-14）。
pub const BANNED_WORD_MAX: usize = 64;
/// `plain_after_ms` 最大多少（总线约定，施工 LV-17）：10 分钟。
pub const PLAIN_AFTER_MAX: u64 = 600_000;
/// `speak_max_ms` 最大多少（总线约定，施工 LV-23）：10 分钟。
pub const SPEAK_MAX_MAX: u64 = 600_000;
/// 场景里有弹幕等着的，主播安静多久就开始想（毫秒，施工 LV-92）。
const CHAT_MS: u64 = 1_000;
/// 场所编号、身份最多多少字节（同核心的场所编号）。
const ID_BYTES: usize = 128;

fn bad(why: &str) -> MethodError {
    MethodError::new("bad_params", why)
}

/// `<平台>:<非空>`、不超过 128 字节、不带控制字符。
fn live_id(value: &Value, field: &str) -> Result<String, MethodError> {
    let text = value
        .as_str()
        .filter(|text| text.len() <= ID_BYTES && !text.chars().any(char::is_control))
        .and_then(|text| {
            text.strip_prefix("live:")
                .filter(|rest| !rest.is_empty())
                .map(|_| text)
        })
        .ok_or_else(|| bad(&format!("{field} must be {PLATFORM}:<something>.")))?;
    Ok(text.to_string())
}

/// `conversation.scene` 的 `banned`（施工 LV-14）：不写是空的；写了必须是字符串数组，最多 [`BANNED_MAX`] 个，每个最多
/// [`BANNED_WORD_MAX`] 个字（去掉两头空白以后算）。空的、只有空白的留着，引擎整理时丢掉。
fn banned(value: &Value) -> Result<Vec<String>, MethodError> {
    let words = match value {
        Value::Null => return Ok(Vec::new()),
        Value::Array(words) => words,
        _ => return Err(bad("banned must be a list of words.")),
    };
    if words.len() > BANNED_MAX {
        return Err(bad(&format!("banned has more than {BANNED_MAX} words.")));
    }
    words
        .iter()
        .map(|word| {
            word.as_str()
                .filter(|word| word.trim().chars().count() <= BANNED_WORD_MAX)
                .map(str::to_string)
                .ok_or_else(|| {
                    bad(&format!(
                        "banned words are strings of at most {BANNED_WORD_MAX} characters."
                    ))
                })
        })
        .collect()
}

/// `plain_after_ms` 没给时回显多少。
#[must_use]
pub fn plain_after_default() -> u64 {
    0
}

/// `conversation.scene` 里的毫秒数 `field`（`plain_after_ms`，施工 LV-17；`speak_max_ms`，施工 LV-23）：不写是 `None`；写了
/// 必须是 0 到 `max` 的整数。
fn millis(value: &Value, field: &str, max: u64) -> Result<Option<u64>, MethodError> {
    match value {
        Value::Null => Ok(None),
        _ => value
            .as_u64()
            .filter(|ms| *ms <= max)
            .map(Some)
            .ok_or_else(|| {
                bad(&format!(
                    "{field} must be a whole number of milliseconds from 0 to {max}."
                ))
            }),
    }
}

/// `conversation.write` 的 `msg`、`external`（施工 LV-43）：不写是 `None`；写了必须是非空、不超过 128 字节、不带控制字符的字符串。
fn optional_id(value: &Value, field: &str) -> Result<Option<String>, MethodError> {
    match value {
        Value::Null => Ok(None),
        Value::String(text)
            if !text.is_empty()
                && text.len() <= ID_BYTES
                && !text.chars().any(char::is_control) =>
        {
            Ok(Some(text.clone()))
        }
        _ => Err(bad(&format!(
            "{field} must be a non-empty string of at most {ID_BYTES} bytes."
        ))),
    }
}

/// `conversation.write` 的种类：`plain`、`named` 是弹幕，`paid` 带要念到的名字 `words`。
fn kind(params: &Value) -> Result<(Kind, Vec<String>), MethodError> {
    match params["kind"].as_str() {
        Some("plain" | "named") => Ok((Kind::Chat, Vec::new())),
        Some("paid") => {
            let words = match &params["words"] {
                Value::Null => Vec::new(),
                Value::Array(words) => words
                    .iter()
                    .map(|word| word.as_str().map(str::to_string))
                    .collect::<Option<Vec<String>>>()
                    .ok_or_else(|| bad("words must be strings."))?,
                _ => return Err(bad("words must be a list.")),
            };
            Ok((Kind::Paid, words))
        }
        _ => Err(bad("kind must be plain, named or paid.")),
    }
}

impl Service {
    /// 登记三个方法（引擎起来以后才 `enable_methods`）。
    pub(super) fn register_conversation(self: &Arc<Service>, ext: &mut Extension) {
        let service = Arc::clone(self);
        ext.method_with(Method::new(METHODS[0]).later(), move |params, from, _| {
            service.scene(params, from)
        });
        let service = Arc::clone(self);
        ext.method_with(Method::new(METHODS[1]).later(), move |params, from, _| {
            service.write(params, from)
        });
        let service = Arc::clone(self);
        ext.method_with(Method::new(METHODS[2]).later(), move |_, _, _| {
            Ok(service.conversation_status())
        });
    }

    /// `conversation.scene`。
    fn scene(&self, params: &Value, from: Option<&str>) -> Result<Value, MethodError> {
        let on = params["on"]
            .as_bool()
            .ok_or_else(|| bad("on must be true or false."))?;
        let mut pace = None;
        let mut cap = None;
        let mut request = SceneRequest {
            on,
            venue: String::new(),
            session: String::new(),
            owner: String::new(),
            notify: None,
            from: from.map(str::to_string),
            banned: Vec::new(),
            look: false,
        };
        if on {
            request.venue = live_id(&params["venue"], "venue")?;
            request.owner = live_id(&params["owner"], "owner")?;
            request.session = params["session"]
                .as_str()
                .filter(|session| !session.is_empty())
                .ok_or_else(|| bad("session must be a session id."))?
                .to_string();
            request.notify = match &params["notify"] {
                Value::Null => None,
                Value::String(name) if !name.is_empty() => Some(name.clone()),
                _ => return Err(bad("notify must be a bus name.")),
            };
            request.banned = banned(&params["banned"])?;
            request.look = match &params["look"] {
                Value::Null => false,
                Value::Bool(look) => *look,
                _ => return Err(bad("look must be true or false.")),
            };
            pace = millis(&params["plain_after_ms"], "plain_after_ms", PLAIN_AFTER_MAX)?;
            cap = millis(&params["speak_max_ms"], "speak_max_ms", SPEAK_MAX_MAX)?;
        }
        let request_banned = request.banned.clone();
        let work = self
            .work
            .get()
            .ok_or_else(|| MethodError::new("not_ready", "The voice engine is not running."))?;
        self.handle()?;
        let (reply, answer) = sync_channel(1);
        work.send(Work::Scene { request, reply })
            .map_err(|_| MethodError::new("not_ready", "The voice engine is not running."))?;
        answer
            .recv_timeout(SCENE_WAIT)
            .map_err(|_| MethodError::new("timeout", "Switching took too long."))??;
        // 切成了：引擎换会话（打断、以前的都不回了、关掉「对它说」，施工 LV-11）；禁词换成这一份，关场景的作废（施工 LV-14）。
        // 场景里一条回答只念头一段（施工 LV-81）：在换会话以前交，换了以后开的轮都照它。
        self.handle()?.brief(on);
        self.handle()?.patience(self.patience(on));
        self.control(Control::Scene)?;
        self.plain_after
            .store(pace.unwrap_or_else(plain_after_default), Ordering::SeqCst);
        self.speak_max.store(cap.unwrap_or(0), Ordering::SeqCst);
        let words = if on { request_banned } else { Vec::new() };
        self.handle()?.banned(words);
        self.address.store(false, Ordering::SeqCst);
        self.journal.note(
            "scene",
            json!({"on": on, "from": from, "venue": params["venue"], "plain_after_ms": pace, "speak_max_ms": cap}),
        );
        if on {
            Ok(
                json!({"plugins": [self.shared.home.silent_plugin], "names": lock(&self.settings).names}),
            )
        } else {
            Ok(json!({}))
        }
    }

    /// 开始想以前要安静多久（施工 LV-92）：场景里没叫它的话照设置，有弹幕的最多等 [`CHAT_MS`]；没有场景的不等。
    fn patience(&self, on: bool) -> Patience {
        if !on {
            return Patience::default();
        }
        let talk_ms = lock(&self.settings).talk_ms.unwrap_or(TALK_MS);
        Patience {
            talk_ms,
            chat_ms: talk_ms.min(CHAT_MS),
        }
    }

    /// 改了设置「直播时等多久再接话」（施工 LV-92）：当场换上，正在直播的也照新的。
    pub fn wait_changed(&self, core: &Core) {
        let new = Settings::from_config_in(&core.config(), &self.options.prefix);
        lock(&self.settings).talk_ms = new.talk_ms;
        let on = lock(&self.shared.scene).is_some();
        if let Ok(handle) = self.handle() {
            handle.patience(self.patience(on));
        }
    }

    /// `conversation.write`：先把它是什么交给调核心的那一头，再把编号交给引擎；什么时候回由引擎定，不会不收。`external` 和场景的
    /// `owner` 一样的是主播自己打的字：当人说的话（付费的照付费的算）。
    fn write(&self, params: &Value, from: Option<&str>) -> Result<Value, MethodError> {
        let scene = lock(&self.shared.scene).clone();
        let Some(scene) = scene.filter(|scene| scene.from.as_deref() == from) else {
            return Err(MethodError::new(
                "no_scene",
                "There is no scene opened by this package.",
            ));
        };
        let seq = params["seq"]
            .as_u64()
            .filter(|seq| *seq < SPOKEN)
            .ok_or_else(|| bad("seq must be the message's sequence number."))?;
        let sender = params["from"]
            .as_str()
            .ok_or_else(|| bad("from must be a name."))?
            .to_string();
        let text = params["text"]
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| bad("text must not be empty."))?
            .to_string();
        let (kind, names) = kind(params)?;
        let msg = optional_id(&params["msg"], "msg")?.unwrap_or_default();
        let external = optional_id(&params["external"], "external")?;
        let owner = external.is_some_and(|external| external == scene.owner);
        let handle = self.handle()?;
        let work = self
            .work
            .get()
            .ok_or_else(|| MethodError::new("not_ready", "The voice engine is not running."))?;
        let kind = if owner && kind == Kind::Chat {
            Kind::Typed
        } else {
            kind
        };
        let _ = work.send(Work::Text(Text {
            session: scene.session,
            seq,
            item: Item {
                kind,
                msg,
                named: params["kind"] == "named",
                pressed: false,
                unheard: false,
                waited: 0,
            },
            owner,
        }));
        let id = seq;
        handle.write(match kind {
            Kind::Paid => Written::Paid { id, names },
            Kind::Typed => Written::Owner { id, text },
            _ => Written::Chat { id, text },
        });
        self.journal.note(
            "write",
            json!({"seq": seq, "from": sender, "kind": params["kind"]}),
        );
        Ok(json!({}))
    }

    /// `conversation.status`：现在的场景、「对它说」开没开、花名册、AI 的叫法、禁词的个数、普通的文字要等多久、一轮最多说多久
    /// （没有闸是 0）。
    fn conversation_status(&self) -> Value {
        let (units, lines) = *lock(&self.shared.load);
        let people: Vec<Value> = self
            .known
            .people()
            .iter()
            .map(|person| json!({"name": person.name, "owner": person.owner}))
            .collect();
        json!({
            "scene": lock(&self.shared.scene).as_ref().map(|scene| scene.venue.clone()),
            "address": self.address.load(Ordering::SeqCst),
            "people": people,
            "names": lock(&self.settings).names,
            "banned": lock(&self.shared.scene).as_ref().map_or(0, |scene| scene.banned),
            "plain_after_ms": self.plain_after.load(Ordering::SeqCst),
            "speak_max_ms": self.speak_max.load(Ordering::SeqCst),
            "units": units,
            "writing": lines,
        })
    }
}
