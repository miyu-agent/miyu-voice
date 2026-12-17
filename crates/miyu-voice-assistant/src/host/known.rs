//! 认识的人的方法（施工 LV-33 乙）：页面「认识的人」和命令行 `miyu listen enroll`、`miyu listen status` 都调它们。只登记成这个包的
//! 方法（`package.methods`），不写进清单的 `[export]`：人的连接（页面、命令行）经 `package.call` 调得到没导出的方法。
//!
//! | 方法 | 做什么 |
//! |---|---|
//! | `people.list` | 认识的人，照登记的先后 |
//! | `people.enroll.start` | 开始登记（新加一个人，或者带 `id` 给已有的人重录）：从引擎开着的那个麦克风抄声音，攒够人声自己结束 |
//! | `people.enroll.status` | 登记到哪里了：攒了多少毫秒的人声、最近的音量；结束了是 `done`（带这个人）或者 `failed` |
//! | `people.enroll.cancel` | 取消登记，什么都不存 |
//! | `people.update` | 改名字、描述、是不是主人 |
//! | `people.remove` | 删掉一个人 |
//!
//! 登记进行当中引擎照常听、照常记（同 LV-5 的 `enroll`：收音的线程把交给引擎的每一块同时抄一份进 [`Tap`]，没有别的处理）。
//! 另有一个参数 `wav`（不在施工单的表里，给命令行 `--wav` 和端到端用）：交一个 16 kHz 单声道的文件，不从麦克风录，当场算完。
//!
//! 改了人以后：存进 `people.json`，告诉引擎的花名册（登记、改名、忘掉名字），换掉 [`Shared`] 里标着主人的人和认识的人那一句。

use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use miyu_ext::{Extension, Method, MethodError};
use serde_json::{Value, json};
use voice_hear::{Embedder, Vad};

use crate::host::capture::{self, Tap};
use crate::host::desk::Shared;
use crate::host::enroll::{Collector, LIMIT_MS, TARGET_MS};
use crate::host::people::{Change, People, Person, Refused, now_ms};
use crate::host::words;

/// 登记进行当中隔多久看一次抄下来的声音。
const POLL: Duration = Duration::from_millis(50);

/// 引擎的花名册（真的是 `voice_engine::Handle`，测试里换成记下来）。
pub trait Ear: Send + Sync {
    /// 登记（同名的换成新的声纹）。
    fn enroll(&self, name: &str, voice: Vec<f32>);
    /// 改名。
    fn rename(&self, from: &str, to: &str);
    /// 忘掉名字。
    fn forget(&self, name: &str);
}

impl Ear for voice_engine::Handle {
    fn enroll(&self, name: &str, voice: Vec<f32>) {
        voice_engine::Handle::enroll(self, name, voice);
    }

    fn rename(&self, from: &str, to: &str) {
        voice_engine::Handle::rename(self, from, to);
    }

    fn forget(&self, name: &str) {
        voice_engine::Handle::forget(self, name);
    }
}

/// 造一对人声检测、声纹提取（真的是载模型；测试里换成假的）。
pub type Tools =
    Box<dyn Fn() -> Result<(Box<dyn Vad + Send>, Box<dyn Embedder + Send>), String> + Send + Sync>;

/// 这一次登记要存成什么样：给已有的人重录时带编号。
#[derive(Debug, Clone)]
struct Target {
    id: Option<String>,
    name: String,
    note: Option<String>,
    owner: Option<bool>,
}

/// 登记到哪里了。
#[derive(Debug, Clone, PartialEq)]
enum State {
    Idle,
    Recording,
    Done(Value),
    Failed(&'static str),
}

/// 现在（或者最近一次）的登记。
struct Job {
    state: State,
    voiced_ms: u64,
    level: f32,
    /// 每开始、取消一次加一：收声音的线程看到变了就停下，什么都不存。
    round: u64,
}

/// 认识的人和登记。
pub struct Known {
    people: Mutex<People>,
    job: Mutex<Job>,
    tap: Tap,
    ear: OnceLock<Arc<dyn Ear>>,
    tools: Tools,
    shared: Arc<Shared>,
    limit: Duration,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn refused((code, why): Refused) -> MethodError {
    MethodError::new(code, why)
}

fn bad(why: &str) -> MethodError {
    MethodError::new("bad_params", why)
}

/// 可以不写的一格：不写、`null` 是 `None`，写了必须是 `pick` 认得的类型。
fn optional<'a, T>(
    params: &'a Value,
    field: &str,
    pick: impl Fn(&'a Value) -> Option<T>,
) -> Result<Option<T>, MethodError> {
    match &params[field] {
        Value::Null => Ok(None),
        value => pick(value)
            .map(Some)
            .ok_or_else(|| bad(&format!("{field} has the wrong type."))),
    }
}

impl Known {
    /// `people` 是读好的（旧文件已经照旧规则标过主人），`tap` 是收音的线程抄声音的地方。
    #[must_use]
    pub fn new(people: People, tap: Tap, tools: Tools, shared: Arc<Shared>) -> Arc<Known> {
        Known::with_limit(people, tap, tools, shared, Duration::from_millis(LIMIT_MS))
    }

    /// 同 [`Known::new`]，多久没攒够算失败由 `limit` 定（测试用）。
    #[must_use]
    pub fn with_limit(
        people: People,
        tap: Tap,
        tools: Tools,
        shared: Arc<Shared>,
        limit: Duration,
    ) -> Arc<Known> {
        let known = Arc::new(Known {
            people: Mutex::new(people),
            job: Mutex::new(Job {
                state: State::Idle,
                voiced_ms: 0,
                level: 0.0,
                round: 0,
            }),
            tap,
            ear: OnceLock::new(),
            tools,
            shared,
            limit,
        });
        known.refresh(&lock(&known.people));
        known
    }

    /// 引擎起来了：之后登记的人交给它的花名册。
    pub fn attach(&self, ear: Arc<dyn Ear>) {
        let _ = self.ear.set(ear);
    }

    /// 以前的 `people.json` 照旧的规则标出主人（[`People::migrate`]，只做一次）：做了的交回标着主人的人。
    ///
    /// # Errors
    ///
    /// 存不进文件：为什么。
    pub fn migrate(&self, owner_voice: &str) -> Result<Option<Vec<String>>, String> {
        let mut people = lock(&self.people);
        if !people.migrate(owner_voice)? {
            return Ok(None);
        }
        self.refresh(&people);
        Ok(Some(people.owners()))
    }

    /// 认识的人（给 `status` 这类用）。
    #[must_use]
    pub fn people(&self) -> Vec<Person> {
        lock(&self.people).list().to_vec()
    }

    /// 登记六个方法。
    pub fn register(self: &Arc<Known>, ext: &mut Extension) {
        let known = Arc::clone(self);
        ext.method_with(Method::new("people.list"), move |_, _, _| Ok(known.list()));
        let known = Arc::clone(self);
        ext.method_with(Method::new("people.enroll.start"), move |params, _, _| {
            known.start(params)
        });
        let known = Arc::clone(self);
        ext.method_with(Method::new("people.enroll.status"), move |_, _, _| {
            Ok(known.status())
        });
        let known = Arc::clone(self);
        ext.method_with(Method::new("people.enroll.cancel"), move |_, _, _| {
            known.cancel();
            Ok(json!({}))
        });
        let known = Arc::clone(self);
        ext.method_with(Method::new("people.update"), move |params, _, _| {
            known.update(params)
        });
        let known = Arc::clone(self);
        ext.method_with(Method::new("people.remove"), move |params, _, _| {
            known.remove(params)
        });
    }

    fn list(&self) -> Value {
        let people: Vec<Value> = lock(&self.people)
            .list()
            .iter()
            .map(Person::shown)
            .collect();
        json!({"people": people})
    }

    /// `people.enroll.start {name, note?, owner?, id?, wav?}`。
    fn start(self: &Arc<Known>, params: &Value) -> Result<Value, MethodError> {
        let name = params["name"]
            .as_str()
            .ok_or_else(|| MethodError::new("bad_name", "Give a name."))?;
        let note = optional(params, "note", Value::as_str)?;
        let owner = optional(params, "owner", Value::as_bool)?;
        let id = optional(params, "id", Value::as_str)?;
        let wav = optional(params, "wav", Value::as_str)?;
        let mut job = lock(&self.job);
        if job.state == State::Recording {
            return Err(MethodError::new(
                "busy",
                "Another enrollment is in progress.",
            ));
        }
        let target = {
            let people = lock(&self.people);
            if let Some(id) = id
                && people.get(id).is_none()
            {
                return Err(MethodError::new(
                    "not_found",
                    format!("Nobody has the id {id}."),
                ));
            }
            if id.is_none() && people.full() {
                return Err(refused((
                    "full",
                    format!(
                        "At most {} people can be enrolled.",
                        crate::host::people::PEOPLE_MAX
                    ),
                )));
            }
            Target {
                id: id.map(str::to_string),
                name: people.check_name(name, id).map_err(refused)?,
                note: note.map(People::check_note).transpose().map_err(refused)?,
                owner,
            }
        };
        if self.ear.get().is_none() {
            return Err(MethodError::new(
                "not_ready",
                "The voice engine is not running.",
            ));
        }
        let (vad, embedder) = (self.tools)().map_err(|why| MethodError::new("not_ready", why))?;
        let mut collector = Collector::new(vad, embedder);
        job.round += 1;
        (job.voiced_ms, job.level) = (0, 0.0);
        if let Some(path) = wav {
            let audio = capture::read_test_wav(path).map_err(|why| bad(&why))?;
            let (voice, ms) = collector.file_voice(&audio).map_err(refused)?;
            job.voiced_ms = ms;
            job.state = match self.save(&target, voice) {
                Ok(person) => State::Done(person),
                Err((code, _)) => State::Failed(code),
            };
            return Ok(json!({"target_ms": TARGET_MS}));
        }
        job.state = State::Recording;
        *lock(&self.tap) = Some(Vec::new());
        let (known, round) = (Arc::clone(self), job.round);
        std::thread::spawn(move || known.collect(round, collector, &target));
        Ok(json!({"target_ms": TARGET_MS}))
    }

    /// 收声音的线程：隔 [`POLL`] 取一次抄下来的，攒够了算声纹、存下；到了时限算失败；开始、取消过的（`round` 变了）停下。
    fn collect(&self, round: u64, mut collector: Collector, target: &Target) {
        let began = Instant::now();
        loop {
            std::thread::sleep(POLL);
            let got = lock(&self.tap)
                .as_mut()
                .map(std::mem::take)
                .unwrap_or_default();
            collector.feed(&got);
            let mut job = lock(&self.job);
            if job.round != round || job.state != State::Recording {
                return;
            }
            (job.voiced_ms, job.level) = (collector.voiced_ms(), collector.level());
            let finished = if collector.full() {
                Some(match collector.voice() {
                    Some(voice) => self
                        .save(target, voice)
                        .map_or_else(|(code, _)| State::Failed(code), State::Done),
                    None => State::Failed("no_voiceprint"),
                })
            } else if began.elapsed() >= self.limit {
                Some(State::Failed("too_quiet"))
            } else {
                None
            };
            if let Some(state) = finished {
                job.state = state;
                *lock(&self.tap) = None;
                return;
            }
        }
    }

    /// 存下这一次登记的人，告诉引擎；交回这一条（给页面看的）。
    fn save(&self, target: &Target, voice: Vec<f32>) -> Result<Value, Refused> {
        let mut people = lock(&self.people);
        let name = people.check_name(&target.name, target.id.as_deref())?;
        let (person, before) = if let Some(id) = &target.id {
            let change = Change {
                name: Some(name),
                note: target.note.clone(),
                owner: target.owner,
                voice: Some(voice),
            };
            people.change(id, change, now_ms())?
        } else {
            let person = people.add(
                name,
                target.note.clone().unwrap_or_default(),
                target.owner.unwrap_or(false),
                voice,
                now_ms(),
            )?;
            let before = person.name.clone();
            (person, before)
        };
        if let Some(ear) = self.ear.get() {
            if before != person.name {
                ear.rename(&before, &person.name);
            }
            ear.enroll(&person.name, person.voice.clone());
        }
        self.refresh(&people);
        Ok(person.shown())
    }

    /// `people.enroll.status`。
    fn status(&self) -> Value {
        let job = lock(&self.job);
        let state = match &job.state {
            State::Idle => "idle",
            State::Recording => "recording",
            State::Done(_) => "done",
            State::Failed(_) => "failed",
        };
        let mut status = json!({"state": state, "voiced_ms": job.voiced_ms, "target_ms": TARGET_MS,
                                "level": job.level});
        match &job.state {
            State::Done(person) => status["person"] = person.clone(),
            State::Failed(error) => status["error"] = json!(error),
            State::Idle | State::Recording => {}
        }
        status
    }

    /// `people.enroll.cancel`：正在登记的停下、什么都不存；回到 `idle`。
    fn cancel(&self) {
        let mut job = lock(&self.job);
        if job.state == State::Recording {
            *lock(&self.tap) = None;
        }
        job.round += 1;
        (job.state, job.voiced_ms, job.level) = (State::Idle, 0, 0.0);
    }

    /// `people.update {id, name?, note?, owner?}`。
    fn update(&self, params: &Value) -> Result<Value, MethodError> {
        let id = params["id"].as_str().ok_or_else(|| bad("Give an id."))?;
        let name = optional(params, "name", Value::as_str)?;
        let note = optional(params, "note", Value::as_str)?;
        let owner = optional(params, "owner", Value::as_bool)?;
        let mut people = lock(&self.people);
        if people.get(id).is_none() {
            return Err(MethodError::new(
                "not_found",
                format!("Nobody has the id {id}."),
            ));
        }
        let change = Change {
            name: name
                .map(|name| people.check_name(name, Some(id)))
                .transpose()
                .map_err(refused)?,
            note: note.map(People::check_note).transpose().map_err(refused)?,
            owner,
            voice: None,
        };
        let (person, before) = people.change(id, change, now_ms()).map_err(refused)?;
        if before != person.name
            && let Some(ear) = self.ear.get()
        {
            ear.rename(&before, &person.name);
        }
        self.refresh(&people);
        Ok(person.shown())
    }

    /// `people.remove {id}`。
    fn remove(&self, params: &Value) -> Result<Value, MethodError> {
        let id = params["id"].as_str().ok_or_else(|| bad("Give an id."))?;
        let mut people = lock(&self.people);
        let removed = people.remove(id).map_err(refused)?;
        if let Some(ear) = self.ear.get() {
            ear.forget(&removed.name);
        }
        self.refresh(&people);
        Ok(json!({}))
    }

    /// 换掉两边共用的：标着主人的人、认识的人那一句。
    fn refresh(&self, people: &People) {
        *lock(&self.shared.owners) = people.owners();
        let text = words::people(people.list());
        let changed = *lock(&self.shared.people) != text;
        *lock(&self.shared.people) = text;
        // 核心认常驻事实的，人名那一句当场换掉（施工 LV-55 接 KF-1）。
        if changed && let Some(work) = self.shared.work.get() {
            let _ = work.try_send(crate::host::desk::Work::People);
        }
    }
}

#[cfg(test)]
mod tests;
