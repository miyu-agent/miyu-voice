//! 交引擎的那两样：一轮的事、朗读工具的语音。真的是引擎的 [`Handle`]（只往心脏的收件箱里放、不等）；测试里换成记下来。

use voice_engine::{Clip, Handle, Thought};

/// 交引擎的口子。每个方法都要马上回。
pub trait EngineSide: Send + Sync {
    /// 一轮的一件事。
    fn think(&self, thought: Thought);
    /// 朗读工具交来的一段语音（施工 LV-12）。
    fn voice(&self, round: u64, text: String, clip: Clip);
}

impl EngineSide for Handle {
    fn think(&self, thought: Thought) {
        self.brain(thought);
    }

    fn voice(&self, round: u64, text: String, clip: Clip) {
        Handle::voice(self, round, text, clip);
    }
}
