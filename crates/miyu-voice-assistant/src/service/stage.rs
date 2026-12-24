//! 引擎、会话交回来的（施工 LV-55）：引擎的字幕事件开关对话窗口、记她在不在说、弹通知；会话的事件看这一轮出没出错；认字、合成
//! 出的岔子弹通知。
//!
//! 通知照原来的那几种（「在听」在收麦的线程上弹）：认成了什么、她答了什么、没听清、哪一步出错、余额用完。一直在听的时候（设置）
//! 只弹出错和余额用完：每一句都弹会刷屏。场景里（直播）一条都不弹（施工 LV-59，闸在通知器前面，[`crate::notify::Notifier::quiet_when`]），
//! 出错的照旧写一行后台日志。

use std::sync::PoisonError;
use std::sync::atomic::Ordering;

use serde_json::Value;

use super::Service;
use crate::failure::Failure;
use crate::host::Hitch;
use crate::notify::{Identity, Notice, Step};
use crate::window::FOLLOW_UP;

impl Service {
    /// 引擎的一条字幕事件（`kind`：`heard`、`saying`、`said`、`round`……，同推给场景的那些，LV-9 施工单第二节）。
    pub(crate) fn staged(&self, event: &Value) {
        let quiet = self.always();
        match event["kind"].as_str() {
            Some("heard") if event["to"] == "ai" && !quiet => {
                let text = event["text"].as_str().unwrap_or_default().to_string();
                self.notifier.show(Notice::Heard(text));
            }
            Some("saying") => {
                self.switches.speaking.store(true, Ordering::SeqCst);
                self.press.saying(event["round"].as_u64());
                let mut turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
                turn.0.push_str(event["text"].as_str().unwrap_or_default());
                if !quiet {
                    self.notifier.show(Notice::Reply {
                        text: turn.0.clone(),
                        done: false,
                    });
                }
            }
            Some("said") => {
                self.switches.speaking.store(false, Ordering::SeqCst);
                let held = event["outcome"] == "held";
                self.press.stopped(held.then(|| self.host.hushes()));
            }
            Some("round") => match event["state"].as_str() {
                Some("started") => {
                    self.window
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .turn_started();
                    self.sign();
                }
                Some(_) => {
                    self.switches.speaking.store(false, Ordering::SeqCst);
                    self.press.over(event["round"].as_u64());
                    self.window
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .turn_ended(FOLLOW_UP);
                    let said = std::mem::take(
                        &mut self.turn.lock().unwrap_or_else(PoisonError::into_inner).0,
                    );
                    if !said.is_empty() && !quiet {
                        self.notifier.show(Notice::Reply {
                            text: said,
                            done: true,
                        });
                    }
                }
                None => {}
            },
            _ => {}
        }
    }

    /// 通知署这个会话的人格（名字、头像，施工 VO-16）；换了人格（另开了会话）跟着换。另开线程问核心，不耽误引擎。
    fn sign(&self) {
        let (Some(core), persona) = (self.core.get(), self.host.persona()) else {
            return;
        };
        let (core, notifier) = (core.clone(), std::sync::Arc::clone(&self.notifier));
        std::thread::spawn(move || {
            notifier.set_identity(
                persona
                    .as_deref()
                    .map_or_else(Identity::default, |persona| Identity::of(&core, persona)),
            );
        });
    }

    /// 会话推来的一条事件：这一轮的模型请求出错结束了的弹一条（施工 VL-1）。只看主线（语音会话、场景的会话）。
    pub(crate) fn watched(&self, session: &str, event: &Value) {
        if self.host.session().as_deref() != Some(session) {
            return;
        }
        let failed = self
            .turn
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .seen(event["kind"].as_str().unwrap_or_default(), &event["body"]);
        if let Some(notice) = failed {
            if let Notice::Trouble(_, why) | Notice::OutOfCredit(_, why) = &notice {
                eprintln!("miyu-voice-assistant: model: {why}");
            }
            self.notifier.show(notice);
        }
    }

    /// 认字、合成出的岔子：哪一步、为什么（余额用完的直说）；没听清的（叫唤醒词才听时）弹「没听清」。
    pub(crate) fn hitched(&self, hitch: Hitch) {
        match hitch {
            Hitch::Recognition(error) => {
                eprintln!("miyu-voice-assistant: stt: {error}");
                self.notifier
                    .show(Failure::of(&error).notice(Step::Recognition));
            }
            Hitch::Speech(error) => {
                eprintln!("miyu-voice-assistant: tts: {error}");
                self.notifier.show(Failure::of(&error).notice(Step::Speech));
            }
            Hitch::Sending(error) => {
                eprintln!("miyu-voice-assistant: session.send: {error}");
                self.notifier
                    .show(Failure::of(&error).notice(Step::Sending));
            }
            Hitch::Unclear => {
                if !self.always() && self.switches.open.load(Ordering::SeqCst) {
                    self.notifier.show(Notice::NotHeard);
                }
            }
        }
    }
}
