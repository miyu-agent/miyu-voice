//! 系统通知（设计 20 第九节第 2 步「响一声提示音、弹一条通知」，施工 VO-16）：一路告诉人现在在干什么：在听、认成了什么、
//! 在想、她答了什么，没听清、哪一步出了错。项目主人 2026-11-10 真机验收：「缺少通知。用户完全不知道中途是什么情况」。
//!
//! 一个线程照先后弹（D-Bus、WinRT 要一会儿，不耽误收麦）；弹不出来的（没有通知服务）说一次，别的照旧。三个平台做得到的不一样（关在这里）：
//! - Linux（freedesktop 的通知服务）：一路的进度换掉上一条（记着上一条的编号，`replaces_id`），只有一条，跟着变；出错的单独
//!   一条，不换掉别的，也不被下一条换掉（施工 VL-1，[`Slot`]）。
//! - Windows、macOS：换不掉上一条，每变一次多弹一条；所以「在听」、回答说到一半的不弹，只弹认成了什么、回答完了、没听清、
//!   出错、开关对话。
//!
//! 署名是会话的人格（名字、有头像的带头像；项目主人 2026-11-10：「通知应该显示人格名称而不是程序名称」）：Linux 写进应用名、
//! 头像当图标，Windows、macOS 头像放进通知里的图。没有人格的署 Miyu。
//!
//! 测试用：设了 `MIYU_VOICE_TEST_NOTICES`（一个文件）的不弹，一条一行 JSON 记进那个文件（端到端测试不往主人桌面上弹）。
//!
//! 什么时候一条都不弹由用它的一方交一道闸（[`Notifier::quiet_when`]，施工 LV-59：语音助手在场景里，例如直播）：每次弹以前问
//! 一次，闸关着的那一条直接丢掉，不排队、不补弹。

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};

use serde_json::json;

mod words;
pub use words::text;

/// 弹一条什么。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// 喊了唤醒词：在听，说吧。
    Listening,
    /// `miyu listen` 开了对话。
    ConversationOn,
    /// 对话结束了：`miyu listen` 关的，叫醒了一直没开口、她答完 30 秒没再说，或者她自己结束的（`end_conversation`）。
    ConversationOff,
    /// 认成了这句、交给她了：在想。
    Heard(String),
    /// 听到有人说话，认不出字（太短、没把握）。
    NotHeard,
    /// 她的回答，到现在说了的；`done` 是这一轮答完了。
    Reply { text: String, done: bool },
    /// 哪一步出了错、为什么。
    Trouble(Step, String),
    /// 哪一步的模型供应商余额或额度用完了（总线方法回 `quota`、模型请求的错分到 `quota`，施工 VL-1）、对方怎么说的：
    /// 要人去充值，标题直说余额不足。
    OutOfCredit(Step, String),
}

/// 出错的那一步。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// 开麦。
    Microphone,
    /// 认字（`stt`）。
    Recognition,
    /// 交给她（会话）。
    Sending,
    /// 念（`tts`）：这一轮只在通知、各个头里看得到回答。
    Speech,
    /// 她答（会话的模型请求出错，这一轮以 `error` 结束，施工 VL-1）。
    Model,
}

impl Notice {
    /// Windows、macOS 换不掉上一条：这几种不弹，免得一句话弹好几条。
    fn passing(&self) -> bool {
        matches!(self, Notice::Listening | Notice::Reply { done: false, .. })
    }

    /// 出错的要人看见（施工 VL-1）：Linux 上单独弹一条，不换掉别的，也不被下一条换掉（[`Slot`]）。
    fn stays(&self) -> bool {
        matches!(self, Notice::Trouble(..) | Notice::OutOfCredit(..))
    }
}

/// Linux 上换掉哪一条（施工 VL-1）：一路的进度（在听、在想、在说）只有一条、跟着变；出错的单独一条，原来也换掉上一条，下一条
/// 「在听」马上就把它换没了，人看不到为什么。Windows、macOS 换不掉上一条，用不上。
#[derive(Debug, Default)]
#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
struct Slot {
    /// 一路进度的那一条的编号。
    last: Option<u32>,
}

#[cfg_attr(any(windows, target_os = "macos"), allow(dead_code))]
impl Slot {
    /// 这一条换掉哪一条：没有的是新弹一条。
    fn replacing(&self, stays: bool) -> Option<u32> {
        if stays { None } else { self.last }
    }

    /// 弹出来了，编号是 `id`。
    fn shown(&mut self, stays: bool, id: u32) {
        if !stays {
            self.last = Some(id);
        }
    }
}

/// 谁在说：会话人格的名字、头像（存成文件的路径，没有的不带）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub avatar: Option<PathBuf>,
}

impl Identity {
    /// 读这个人格的名字、头像（`persona.get`、`persona.avatar`）；头像写进包的运行目录（`MIYU_RUNTIME_DIR`，文件名带版本，
    /// 换了头像换文件），通知服务照路径读。读不到名字的署 Miyu，没有头像、写不成的不带。
    #[must_use]
    pub fn of(core: &miyu_ext::Core, persona: &str) -> Identity {
        let name = core
            .call("persona.get", json!({"persona": persona}))
            .ok()
            .and_then(|answer| answer["name"].as_str().map(str::to_string))
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| "Miyu".to_string());
        let avatar = core
            .call("persona.avatar", json!({"persona": persona}))
            .ok()
            .and_then(|answer| {
                save_avatar(
                    &answer,
                    &PathBuf::from(std::env::var_os("MIYU_RUNTIME_DIR")?),
                )
            });
        Identity { name, avatar }
    }
}

/// `persona.avatar` 的回应存成 `dir` 里的文件：`{avatar（版本）, media_type, data（base64）}`，没有头像的都是 `null`。
fn save_avatar(answer: &serde_json::Value, dir: &std::path::Path) -> Option<PathBuf> {
    use base64::Engine as _;
    let version = answer["avatar"].as_str()?;
    let extension = match answer["media_type"].as_str()? {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => return None,
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(answer["data"].as_str()?)
        .ok()?;
    let stamp: String = version
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(16)
        .collect();
    let path = dir.join(format!("avatar-{stamp}.{extension}"));
    if !path.exists() {
        std::fs::create_dir_all(dir).ok()?;
        std::fs::write(&path, bytes).ok()?;
    }
    Some(path)
}

impl Default for Identity {
    fn default() -> Identity {
        Identity {
            name: "Miyu".to_string(),
            avatar: None,
        }
    }
}

/// 弹通知的：交给它的照先后弹。
pub struct Notifier {
    queue: Mutex<mpsc::Sender<(Notice, String, Identity)>>,
    /// 人的语言（核心握手、配置变了时给的）。
    language: Mutex<String>,
    /// 署谁的名（会话的人格）。
    identity: Mutex<Identity>,
    /// 这时一条都不弹（施工 LV-59）；没有的一直弹。
    quiet: Option<Box<dyn Fn() -> bool + Send + Sync>>,
}

impl Notifier {
    /// 起弹通知的线程。
    #[must_use]
    pub fn start() -> Notifier {
        let (queue, notices) = mpsc::channel::<(Notice, String, Identity)>();
        let record = std::env::var_os("MIYU_VOICE_TEST_NOTICES").map(std::path::PathBuf::from);
        std::thread::spawn(move || {
            let mut shown = platform::Shown::default();
            for (notice, language, identity) in notices {
                if record.is_none() && !platform::REPLACES && notice.passing() {
                    continue;
                }
                let (title, body) = text(&notice, &language, &identity.name);
                match &record {
                    Some(path) => {
                        let line = json!({"app": identity.name, "title": title, "body": body,
                                          "avatar": identity.avatar.is_some()})
                        .to_string();
                        if let Ok(mut file) = std::fs::OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(path)
                        {
                            let _ = writeln!(file, "{line}");
                        }
                    }
                    None => shown.show(&identity, &title, &body, notice.stays()),
                }
            }
        });
        Notifier {
            queue: Mutex::new(queue),
            language: Mutex::new("en".to_string()),
            identity: Mutex::new(Identity::default()),
            quiet: None,
        }
    }

    /// 只给测试用：不起弹通知的线程，交给它的照先后排进交回的那一头（不往桌面上弹）。
    #[cfg(test)]
    pub(crate) fn recording() -> (Notifier, mpsc::Receiver<(Notice, String, Identity)>) {
        let (queue, notices) = mpsc::channel();
        let notifier = Notifier {
            queue: Mutex::new(queue),
            language: Mutex::new("en".to_string()),
            identity: Mutex::new(Identity::default()),
            quiet: None,
        };
        (notifier, notices)
    }

    /// 装一道闸：`quiet` 交回真的时候交来的通知一条都不弹（施工 LV-59：场景里）。每次弹以前问一次。
    #[must_use]
    pub fn quiet_when(mut self, quiet: impl Fn() -> bool + Send + Sync + 'static) -> Notifier {
        self.quiet = Some(Box::new(quiet));
        self
    }

    /// 换署名（会话的人格）。
    pub fn set_identity(&self, identity: Identity) {
        *self.identity.lock().unwrap_or_else(PoisonError::into_inner) = identity;
    }

    /// 换人的语言（`zh`、`en`、`ja`）。
    pub fn set_language(&self, language: &str) {
        *self.language.lock().unwrap_or_else(PoisonError::into_inner) = language.to_string();
    }

    /// 弹一条（排在后面，马上回）；闸关着（[`Notifier::quiet_when`]）的丢掉。
    pub fn show(&self, notice: Notice) {
        if self.quiet.as_ref().is_some_and(|quiet| quiet()) {
            return;
        }
        let language = self
            .language
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let identity = self
            .identity
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let _ = self
            .queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send((notice, language, identity));
    }
}

/// Linux 这一类：freedesktop 的通知服务，换掉上一条。
#[cfg(all(unix, not(target_os = "macos")))]
mod platform {
    use notify_rust::{Hint, Notification};

    use super::Identity;

    /// 能换掉上一条。
    pub const REPLACES: bool = true;

    /// 弹过的：一路进度的那一条（下一条换掉它，[`super::Slot`]），弹不出来的说过没有。
    #[derive(Default)]
    pub struct Shown {
        slot: super::Slot,
        failed: bool,
    }

    impl Shown {
        /// `stays` 是出错的那种：单独一条，不换别的、不被换掉。
        pub fn show(&mut self, identity: &Identity, title: &str, body: &str, stays: bool) {
            let mut notification = Notification::new();
            notification
                .appname(&identity.name)
                .summary(title)
                .body(&escaped(body))
                .hint(Hint::Category("im".to_string()));
            // 有头像的头像当图标，没有的不放图标。
            if let Some(avatar) = identity.avatar.as_ref().and_then(|path| path.to_str()) {
                notification.icon(avatar);
            }
            if let Some(id) = self.slot.replacing(stays) {
                notification.id(id);
            }
            match notification.show() {
                Ok(handle) => {
                    self.slot.shown(stays, handle.id());
                    self.failed = false;
                }
                Err(error) => {
                    if !self.failed {
                        eprintln!("miyu-voice-assistant: notifications: {error}");
                    }
                    self.failed = true;
                }
            }
        }
    }

    /// 正文转义成纯文字（审计 #124）：freedesktop 规范里正文是标记，`<Vec<T>>`、`&` 原样发会被当标签吞掉；标题不是标记，不转。
    pub(super) fn escaped(body: &str) -> String {
        body.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }
}

/// Windows、macOS：换不掉上一条，每条新弹。
#[cfg(any(windows, target_os = "macos"))]
mod platform {
    use notify_rust::Notification;

    use super::Identity;

    /// 能换掉上一条。
    pub const REPLACES: bool = false;

    /// 弹不出来的说过没有。
    #[derive(Default)]
    pub struct Shown {
        failed: bool,
    }

    impl Shown {
        /// 每条都是新弹的，`stays` 用不上。
        pub fn show(&mut self, identity: &Identity, title: &str, body: &str, _stays: bool) {
            let mut notification = Notification::new();
            notification
                .appname(&identity.name)
                .summary(title)
                .body(body);
            // 有头像的放进通知里的图，没有的不放。
            if let Some(avatar) = identity.avatar.as_ref().and_then(|path| path.to_str()) {
                notification.image_path(avatar);
            }
            match notification.show() {
                Ok(_) => self.failed = false,
                Err(error) => {
                    if !self.failed {
                        eprintln!("miyu-voice-assistant: notifications: {error}");
                    }
                    self.failed = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
