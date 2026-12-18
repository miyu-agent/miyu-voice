//! 主线缓存（施工 LV-37）：主线推来的旁听人话（`message.user`，外部身份说的，探针第 6 条）的平台编号（`venue.msg`），开轮时
//! 填「只回这几条」。

use std::collections::VecDeque;

use serde_json::Value;

/// 一条推来的事件里的序号和平台编号：`message.user`、外部身份说的、带 `seq` 和 `venue.msg`；别的交回 `None`。
fn msg_of(event: &Value) -> Option<(u64, String)> {
    if event["kind"] != "message.user" || event["by"]["kind"] != "external" {
        return None;
    }
    let seq = event["seq"].as_u64()?;
    let msg = event["body"]["venue"]["msg"].as_str()?;
    Some((seq, msg.to_string()))
}

/// 主线缓存：最多 `max` 条，满了丢最早的。
#[derive(Debug, Clone)]
pub(super) struct Cache {
    msgs: VecDeque<(u64, String)>,
    max: usize,
}

impl Cache {
    pub(super) fn new(max: usize) -> Cache {
        Cache {
            msgs: VecDeque::new(),
            max: max.max(1),
        }
    }

    /// 推来一条事件：是带平台编号的人话就记下。
    pub(super) fn push(&mut self, event: &Value) {
        let Some((seq, msg)) = msg_of(event) else {
            return;
        };
        if self.msgs.iter().any(|(kept, _)| *kept == seq) {
            return;
        }
        while self.msgs.len() >= self.max {
            self.msgs.pop_front();
        }
        self.msgs.push_back((seq, msg));
    }

    /// 序号 `seq` 的那一句的平台编号。
    pub(super) fn get(&self, seq: u64) -> Option<&str> {
        self.msgs
            .iter()
            .find(|(kept, _)| *kept == seq)
            .map(|(_, msg)| msg.as_str())
    }
}
