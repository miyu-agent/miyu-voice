//! 进出的类型。

use crate::host::turns::Sent;

/// 要开的一轮。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub round: u64,
    /// 要回的几条在会话里的序号，照先后。
    pub lines: Vec<u64>,
    /// 「当前情况」那一句。
    pub note: String,
    /// 平常带不带那一句：唤醒词对话不带，只在一条能回的都没有的时候用它开轮。
    pub tail: bool,
    pub direct: bool,
}

/// 要调用者做的一件事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Do {
    /// 要一张画面，放进现在的会话，结果交 [`super::Rounds::looked`]；`to` 是要回的几条。
    Look { round: u64, to: Vec<u64> },
    /// 开轮、并进（`session.respond`），一回来就把结果交 [`super::Rounds::responded`]。
    Respond(Respond),
    /// 打断（`session.interrupt`，排着的留着）；没打成的记一笔，不用交回来。
    Interrupt { round: u64, session: String },
    /// 取回朗读工具交出的语音，当那一轮的一句。
    Fetch { session: String, sent: Sent },
    /// 报给引擎。
    Tell { round: u64, tell: Tell },
}

/// 一次 `session.respond`。`fact` 只在 `to` 里没有要回的时候有：照它开这一轮。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Respond {
    pub round: u64,
    pub session: String,
    pub to: Vec<u64>,
    pub tail: Option<String>,
    pub fact: Option<String>,
    pub direct: bool,
    /// 并进的是哪一句（[`super::Rounds::join`] 的 `id`）；开轮的没有。
    pub join: Option<u64>,
}

/// 一轮的事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tell {
    /// 外面开的一轮开始了：`seq` 是开它的那一条，`owner` 是主人打的字。
    Foreign { seq: u64, owner: bool },
    /// 写出了一段字。
    Text(String),
    /// 一条回答写完了，后面可能还有。
    Next,
    /// 开始用工具（`stay_silent` 不算）。
    Working,
    /// 一句话并进去成没成。
    Joined { id: u64, joined: bool },
    /// 它调了 `stay_silent`，结束了。
    Silent,
    /// 结束了；一句都没写的也是它选择不说。
    Ended,
    /// 出错，结束了。
    Failed,
    /// 有人在界面里按了停止：当「让它停」。
    Stopped,
}
