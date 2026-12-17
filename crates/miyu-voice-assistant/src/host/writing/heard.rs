//! 主线缓存（施工 LV-37）：主线推来的旁听人话（`message.user`，带 `by`、`body.venue`，探针第 6 条），分叉时照它抄进支线、
//! 开轮时取平台编号；记回主线的字怎么拆成一行行。

use std::collections::VecDeque;

use serde_json::Value;

/// 主线里的一条人话。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// 在主线里的序号。
    pub seq: u64,
    /// 文字（字块接起来）。
    pub text: String,
    /// 平台身份（`by.id`）。
    pub external: String,
    /// 说话人的写法（`venue.name`）。
    pub name: Option<String>,
    /// 平台编号（`venue.msg`）。
    pub msg: Option<String>,
}

impl Line {
    /// 从推来的一条事件取：`message.user`、外部身份说的、带 `seq`；别的交回 `None`。
    #[must_use]
    pub fn from_event(event: &Value) -> Option<Line> {
        if event["kind"] != "message.user" || event["by"]["kind"] != "external" {
            return None;
        }
        let seq = event["seq"].as_u64()?;
        let external = event["by"]["id"].as_str()?.to_string();
        let body = &event["body"];
        let text: String = body["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect();
        let field = |name: &str| body["venue"][name].as_str().map(str::to_string);
        Some(Line {
            seq,
            text,
            external,
            name: field("name"),
            msg: field("msg"),
        })
    }
}

/// 主线缓存：最多 `max` 条，满了丢最早的。
#[derive(Debug, Clone)]
pub(super) struct Cache {
    lines: VecDeque<Line>,
    max: usize,
}

impl Cache {
    pub(super) fn new(max: usize) -> Cache {
        Cache {
            lines: VecDeque::new(),
            max: max.max(1),
        }
    }

    /// 推来一条事件：是人话就记下。
    pub(super) fn push(&mut self, event: &Value) {
        let Some(line) = Line::from_event(event) else {
            return;
        };
        if self.lines.iter().any(|kept| kept.seq == line.seq) {
            return;
        }
        while self.lines.len() >= self.max {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    pub(super) fn get(&self, seq: u64) -> Option<&Line> {
        self.lines.iter().find(|line| line.seq == seq)
    }

    /// 序号大于 `upto` 的最近 `max` 条（照先后）。
    pub(super) fn after(&self, upto: u64, max: usize) -> Vec<Line> {
        let later: Vec<&Line> = self.lines.iter().filter(|line| line.seq > upto).collect();
        let skip = later.len().saturating_sub(max);
        later.into_iter().skip(skip).cloned().collect()
    }
}

/// 记回主线的字：几句照先后接起来，一行不超过 `max` 个字（核心渲染一行截在这里），接上下一句会超的另起一行；一句本身就超过的
/// 按 `max` 个字一截截拆。
#[must_use]
pub(super) fn split(texts: &[String], max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut out: Vec<String> = Vec::new();
    let mut line = String::new();
    let mut count = 0;
    for text in texts.iter().filter(|text| !text.trim().is_empty()) {
        let chars = text.chars().count();
        if count > 0 && count + chars > max {
            out.push(std::mem::take(&mut line));
            count = 0;
        }
        for c in text.chars() {
            if count == max {
                out.push(std::mem::take(&mut line));
                count = 0;
            }
            line.push(c);
            count += 1;
        }
    }
    if !line.is_empty() {
        out.push(line);
    }
    out
}
