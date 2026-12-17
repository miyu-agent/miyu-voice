//! 交引擎的那几样（施工 LV-43）：宿主「在写的回答」（[`crate::host::writing`]）交回的事里，交引擎的（头脑的事件、朗读工具的语音、
//! 报好、撤掉、建后续）经这个 trait 交出去。真的是引擎的 [`Handle`]（只往心脏的收件箱里放、不等）；测试里换成记下来。

use voice_engine::{Clip, Handle, Thought};
use voice_floor::Kind;

use crate::host::writing::Class;

/// 交引擎的口子。每个方法都要马上回（调的一方拿着「在写的回答」的锁）。
pub trait EngineSide: Send + Sync {
    /// 头脑的一个事件（轮是场控的轮）。
    fn think(&self, thought: Thought);
    /// 这个单位好了。
    fn ready(&self, id: &str);
    /// 撤掉这个单位。
    fn withdraw(&self, id: &str);
    /// 建一个后续。
    fn follow(&self, id: &str, kind: Kind);
    /// 朗读工具交来的一段语音（施工 LV-12）。
    fn voice(&self, round: u64, text: String, clip: Clip);
}

impl EngineSide for Handle {
    fn think(&self, thought: Thought) {
        self.brain(thought);
    }

    fn ready(&self, id: &str) {
        Handle::ready(self, id);
    }

    fn withdraw(&self, id: &str) {
        Handle::withdraw(self, id);
    }

    fn follow(&self, id: &str, kind: Kind) {
        Handle::follow(self, id, kind);
    }

    fn voice(&self, round: u64, text: String, clip: Clip) {
        Handle::voice(self, round, text, clip);
    }
}

/// 「在写的回答」的一类换成场控的种类（付费的后续不带词：不查致谢，LV-36）。
#[must_use]
pub fn kind(class: Class) -> Kind {
    match class {
        Class::Paid => Kind::Paid { words: Vec::new() },
        Class::Named => Kind::Named,
        Class::Plain => Kind::Plain,
        Class::Owner => Kind::Owner,
    }
}
