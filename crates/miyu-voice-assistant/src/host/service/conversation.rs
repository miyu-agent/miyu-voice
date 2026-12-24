//! 总线上的 `conversation`（施工 LV-9 第二节）：`scene` 把引擎切到别的包给的会话上（或者切回来），`write` 交来一条文字，
//! `status` 给直播包的面板。参数照约定检查，不对的回 `bad_params`。
//!
//! `scene` 的切换由调核心的那一头（`desk`）照先后做，这里等它做完（最多 [`SCENE_WAIT`]）；切成了再告诉引擎换了会话
//! （`Control::Switch`，施工 LV-11）：打断正在跑的一轮、丢掉排着的句子、关掉「对它说」，不带「让它停」之后那 30 秒。
//! 场景给的 `plain_after_ms`（施工 LV-17）放在同一个 `Control::Switch` 里，和换会话同一时刻进场控；关场景、没给的回到宿主的
//! 默认值。`status` 交回最近一次切换交给引擎的数。场景给的 `speak_max_ms`（施工 LV-23，一轮最多说多久）也在同一个
//! `Control::Switch` 里；关场景、没给、0 都是没有闸，`status` 回 0。
//! `write` 交给在写的回答（施工 LV-43）：收不下回 `busy`；收下了先把行号和序号交给调核心的那一头、交给引擎（场控建单位），
//! 再开轮（主线忙就等，施工 LV-60）。`status` 另报 `units`（还没播完的文字单位）、`writing`（正在写的线：只有主线，0 或者 1）。

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::sync_channel;
use std::time::Duration;

use miyu_ext::{Extension, Method, MethodError};
use serde_json::{Value, json};
use voice_engine::Control;
use voice_floor::{Kind, Written};

use crate::host::writing::{Class, In, Text};

use super::{Service, lock};
use crate::host::desk::{SceneRequest, Work};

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

/// 宿主自己的「普通的文字要离 AI 上次说完多久」（毫秒）：0（施工 LV-43，设计 LV-34 第九节第 12 条：两条回答之间只有间隔表那一段
/// 停顿）。起引擎时交给场控，场景没给 `plain_after_ms` 时也用它。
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

/// `conversation.write` 的种类：`plain`、`named`、`paid`（带 `words`）。
fn kind(params: &Value) -> Result<Kind, MethodError> {
    match params["kind"].as_str() {
        Some("plain") => Ok(Kind::Plain),
        Some("named") => Ok(Kind::Named),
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
            Ok(Kind::Paid { words })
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
        work.try_send(Work::Scene { request, reply })
            .map_err(|_| MethodError::new("busy", "Too much is queued; try again."))?;
        answer
            .recv_timeout(SCENE_WAIT)
            .map_err(|_| MethodError::new("timeout", "Switching took too long."))??;
        // 切成了（[`Service::switched`]）：引擎换会话（打断、丢掉排着的、关掉「对它说」，施工 LV-11），普通的文字要等多久跟
        // 着一起换（关场景、没给的回到默认，施工 LV-17），一轮最多说多久也一起换（关场景、没给的没有闸，施工 LV-23）；禁词
        // 换成这一份，关场景的作废（施工 LV-14）。
        // 场景里一条回答只念头一段（施工 LV-81）：在换会话以前交，换了以后开的轮都照它。
        self.handle()?.brief(on);
        self.switched(Control::Switch {
            plain_after: Some(pace.unwrap_or_else(plain_after_default)),
            speak_max: cap,
        })?;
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

    /// 告诉引擎换了会话。换会话以后、引擎知道以前交来的文字，引擎换会话时会忘掉：在写的回答跟着再清一次（各推 `dropped`），不然
    /// 宿主一直等着场控来请它、播它（施工 LV-70）。拿着锁交：这以后交来的文字一定排在「换会话」后面到引擎。
    fn switched(&self, control: Control) -> Result<(), MethodError> {
        let main = lock(&self.shared.session).clone();
        let core = {
            let mut writing = lock(&self.shared.writing);
            self.control(control)?;
            let todos = writing.handle(crate::host::desk::now_ms(), In::Switch { main });
            self.shared.apply(todos)
        };
        self.shared.queue(core);
        Ok(())
    }

    /// `conversation.write`：交给在写的回答（施工 LV-43）。收不下（普通的、点名的，没播完的太多或者在「让它停」以后的那段时
    /// 间里）回 `busy`，什么都不建；收下了先把行号和序号交给调核心的那一头、交给引擎（场控记下、「对谁说」记下）：场上空了
    /// 场控才请写（施工 LV-70）。`external` 和场景的 `owner` 一样的是主播自己打的字：算主人直接说的，不等，当场去写（付费的
    /// 照付费的算）。
    fn write(&self, params: &Value, from: Option<&str>) -> Result<Value, MethodError> {
        let owner = lock(&self.shared.scene)
            .as_ref()
            .filter(|scene| scene.from.as_deref() == from)
            .map(|scene| scene.owner.clone());
        let Some(owner) = owner else {
            return Err(MethodError::new(
                "no_scene",
                "There is no scene opened by this package.",
            ));
        };
        let seq = params["seq"]
            .as_u64()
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
        let mut kind = kind(params)?;
        let msg = optional_id(&params["msg"], "msg")?;
        let external = optional_id(&params["external"], "external")?;
        let owner = external.is_some_and(|external| external == owner);
        if owner && !matches!(kind, Kind::Paid { .. }) {
            kind = Kind::Owner;
        }
        let words = match &kind {
            Kind::Paid { words } => words.clone(),
            _ => Vec::new(),
        };
        let class = match kind {
            Kind::Paid { .. } => Class::Paid,
            Kind::Named => Class::Named,
            Kind::Plain => Class::Plain,
            Kind::Owner => Class::Owner,
        };
        let handle = self.handle()?.clone();
        let work = self
            .work
            .get()
            .ok_or_else(|| MethodError::new("not_ready", "The voice engine is not running."))?;
        let id = format!("T{seq}");
        let unit = Text { seq, class, msg };
        let core = {
            let mut writing = lock(&self.shared.writing);
            let todos = writing
                .text(crate::host::desk::now_ms(), unit)
                .map_err(|_| {
                    MethodError::new(
                        "busy",
                        "Too many replies are waiting; this text was not taken.",
                    )
                })?;
            // 行号的表在调核心的那一头先对上（补谢时要它带的词），再交引擎：主人的场控先有这个单位，之后的报好才认得出。
            let booked = Work::Text {
                id: id.clone(),
                seq,
                from: sender.clone(),
                words,
                owner,
            };
            if work.try_send(booked).is_err() {
                self.journal.note("write", json!({"dropped": seq}));
            }
            handle.write(Written {
                id,
                from: sender.clone(),
                text,
                kind,
            });
            self.shared.apply(todos)
        };
        self.shared.queue(core);
        self.journal.note(
            "write",
            json!({"seq": seq, "from": sender, "kind": params["kind"]}),
        );
        Ok(json!({}))
    }

    /// `conversation.status`：现在的场景、「对它说」开没开、花名册、AI 的叫法、禁词的个数、普通的文字要等多久、一轮最多说多久
    /// （没有闸是 0）。
    fn conversation_status(&self) -> Value {
        let (units, lines) = {
            let writing = lock(&self.shared.writing);
            (writing.unfinished(), writing.writing())
        };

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
