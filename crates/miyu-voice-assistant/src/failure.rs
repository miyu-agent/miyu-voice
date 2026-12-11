//! 出了错怎么告诉人（施工 VL-1）：总线方法回的错带上是不是余额或额度用完了（`quota`），通知的标题照它直说余额不足；她这一轮
//! 答不了（会话的模型请求出错、这一轮以 `error` 结束）也弹一条，原来什么都不说，人只听到她不出声。

use miyu_ext::CoreError;
use serde_json::Value;
use voice_common::refusal;

use crate::notify::{Notice, Step};

/// 模型请求出错、事件里没写原因时的那一句。
const MODEL_FAILED: &str = "The model request failed.";

/// 一次出错：为什么，是不是模型供应商的余额或额度用完了。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// 给人看的原因（程序、供应商自己说的）。
    pub why: String,
    /// 余额或额度用完了。
    pub quota: bool,
}

impl Failure {
    /// 核心回的错：原因照 [`refusal::why`]，余额照 [`refusal::quota`]。
    #[must_use]
    pub fn of(error: &CoreError) -> Failure {
        Failure {
            why: refusal::why(error),
            quota: refusal::quota(error),
        }
    }

    /// 出在 `step` 这一步的通知：余额或额度用完的是 [`Notice::OutOfCredit`]，别的是 [`Notice::Trouble`]。
    #[must_use]
    pub fn notice(self, step: Step) -> Notice {
        if self.quota {
            Notice::OutOfCredit(step, self.why)
        } else {
            Notice::Trouble(step, self.why)
        }
    }
}

impl From<String> for Failure {
    fn from(why: String) -> Failure {
        Failure { why, quota: false }
    }
}

/// 这一轮她答不答得了：记下最近一次模型请求的错（`model.called` 的 `error`：`class`、`message`），这一轮以 `error` 结束时交回
/// 一条通知。后来又请求成功了的（内核重试、换了模型）不算。
#[derive(Debug, Default)]
pub struct TurnFailure {
    last: Option<Failure>,
}

impl TurnFailure {
    /// 会话推来一条事件（`kind`、`body`）：这一轮出错结束了的交回要弹的通知。
    pub fn seen(&mut self, kind: &str, body: &Value) -> Option<Notice> {
        match kind {
            "turn.started" => self.last = None,
            "model.called" => {
                self.last = body["error"].as_object().map(|error| Failure {
                    why: error
                        .get("message")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|said| !said.is_empty())
                        .unwrap_or(MODEL_FAILED)
                        .to_string(),
                    quota: error.get("class").and_then(Value::as_str) == Some("quota"),
                });
            }
            "turn.ended" => {
                let last = self.last.take();
                if body["reason"] == "error" {
                    let failure = last.unwrap_or_else(|| Failure::from(MODEL_FAILED.to_string()));
                    return Some(failure.notice(Step::Model));
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests;
