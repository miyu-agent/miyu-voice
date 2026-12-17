//! 追问窗口（设计 20 第九节「规程」第 5 步）：开着的时候说话不用唤醒词。她这一轮在想、在说的时候一直开着，不计时；一轮完了、
//! 念完了再开 30 秒。这一轮半路结束了对话的（`miyu listen off` 关的、她自己调 `end_conversation` 结束的），这一轮完了不再开。

use std::time::{Duration, Instant};

/// 念完以后追问窗口开多久（第 5 步）。
pub const FOLLOW_UP: Duration = Duration::from_secs(30);

/// 窗口。
#[derive(Debug, Default)]
pub struct Window {
    /// 她这一轮还在想、在说。
    in_turn: bool,
    /// 念完以后开到什么时候。
    until: Option<Instant>,
    /// 这一轮半路结束了对话：这一轮完了不开追问窗口。
    closed: bool,
}

impl Window {
    /// 现在开着没有。
    #[must_use]
    pub fn open(&self) -> bool {
        self.in_turn || self.until.is_some_and(|until| Instant::now() < until)
    }

    /// 她开始想了。
    pub fn turn_started(&mut self) {
        self.in_turn = true;
    }

    /// 这一轮完了、念完了：开 `follow_up` 这么久的追问窗口；半路结束了对话的不开。
    pub fn turn_ended(&mut self, follow_up: Duration) {
        self.in_turn = false;
        self.until = (!std::mem::take(&mut self.closed)).then(|| Instant::now() + follow_up);
    }

    /// 结束对话：追问窗口收掉；她还在这一轮里的，这一轮完了也不再开。交回她还在不在这一轮里。
    pub fn close(&mut self) -> bool {
        self.until = None;
        self.closed = self.in_turn;
        self.in_turn
    }
}

#[cfg(test)]
mod tests;
