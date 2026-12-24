//! 行号的表（从 `desk.rs` 拆出来，施工 LV-79）：听到的话记进会话、拿到序号，文字参与者的行带着序号来；行号换成序号、说话
//! 人、词。

use serde_json::json;
use voice_engine::{LINES_MAX, Line};
use voice_floor::To;
use voice_hear::Confidence;

use super::{Desk, Hitch, gone, lock};

/// 记进会话的一行：行号、序号、说话人的写法、付费的词。
#[derive(Debug, Clone)]
pub(super) struct Booked {
    pub(super) id: String,
    pub(super) seq: u64,
    pub(super) name: String,
    pub(super) words: Vec<String>,
    /// 算不算对 AI 说的、因为什么（施工 LV-84）。
    pub(super) toward: Toward,
    /// 声音认出来的主人、把握「确定」、判断是「对 AI 说」（施工 LV-12：回它的轮可以担保 `direct`）。
    pub(super) direct: bool,
    /// 主人说的：声音认出来的主人、把握「确定」，或者主人自己打的字（施工 LV-79：回的全是它的轮，要画面时才担保）。
    pub(super) owner: bool,
}

/// 一行算不算对 AI 说的、因为什么（施工 LV-84）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Toward {
    /// 不算（文字参与者的也是这一种）。
    No,
    /// 只因为 AI 刚说完他就说了话。
    After,
    /// 叫了它的名字，或者按着「对它说」。
    Called,
}

impl Desk {
    /// 平台上的身份：主人是这个场所里主人的身份，别人是 `<前缀>:<写法>`。
    fn identity(&self, speaker: &str) -> String {
        // 主人私聊（施工 LV-55）：只有主人一个对方，谁说的都照主人记。
        let private = self.shared.home.private && self.place.venue == self.shared.home.venue;
        if private || self.is_owner(speaker) {
            self.place.owner.clone()
        } else {
            format!("{}:{speaker}", self.place.prefix)
        }
    }

    /// 记成旁听；会话没了的重开一次、重发一次（场景里的会话没了：回到自己的会话，这一句不重发）。
    pub(super) fn record(&mut self, id: String, line: &Line) {
        self.sent += 1;
        let external = self.identity(&line.speaker);
        let name = written(line);
        let msg = format!("{}-{}", self.stamp, self.sent);
        let params = |session: &str| {
            json!({"session": session, "text": line.text, "as": {"external": external},
                   "venue": {"msg": msg, "ambient": true, "name": name}})
        };
        let Some(session) = self.session() else {
            return;
        };
        let mut sent = self.call("session.send", params(&session));
        if let Err(error) = &sent
            && gone(error)
        {
            if lock(&self.shared.scene).is_some() {
                self.lost_scene();
                return;
            }
            if self.open().is_ok()
                && let Some(session) = self.session()
            {
                sent = self.call("session.send", params(&session));
            }
        }
        let sent = match sent {
            Ok(answer) => answer,
            Err(error) => {
                // 交不给 AI（施工 LV-55：语音助手照它弹「交不给 Miyu」）。
                if let Some(hitch) = self.shared.hitch.get() {
                    hitch(Hitch::Sending(error));
                }
                return;
            }
        };
        let Some(seq) = sent["events"][0].as_u64() else {
            return;
        };
        let owner = self.is_owner(&line.speaker) && line.confidence == Confidence::Sure;
        self.book(Booked {
            id,
            seq,
            name,
            words: Vec::new(),
            toward: match line.to {
                To::Ai if line.reply => Toward::After,
                To::Ai => Toward::Called,
                _ => Toward::No,
            },
            direct: owner && line.to == To::Ai,
            owner,
        });
    }

    /// 行号和序号对上。
    pub(super) fn book(&mut self, booked: Booked) {
        self.lines.push_back(booked);
        while self.lines.len() > LINES_MAX {
            self.lines.pop_front();
        }
    }

    /// 这几行只是接着 AI 说的（施工 LV-84）：有接它的话的，没有一行叫了它。
    pub(super) fn only_replies(&self, ids: &[String]) -> bool {
        let any = |toward| {
            self.lines
                .iter()
                .any(|line| line.toward == toward && ids.contains(&line.id))
        };
        any(Toward::After) && !any(Toward::Called)
    }

    /// 行号换成序号（没记上的跳过），连同最后一行的说话人、这几行付费的词。
    pub(super) fn seqs(&self, ids: &[String]) -> (Vec<u64>, Option<String>, Vec<String>) {
        let mut seqs = Vec::new();
        let mut speaker = None;
        let mut words = Vec::new();
        for id in ids {
            if let Some(booked) = self.lines.iter().find(|booked| booked.id == *id) {
                seqs.push(booked.seq);
                speaker = Some(booked.name.clone());
                words.extend(booked.words.iter().cloned());
            }
        }
        (seqs, speaker, words)
    }
}

/// 这一行的说话人在会话里怎么写：认人的把握是「可能」的，名字后面加 `?`（例如 `阿明?`）；认不出的照旧是 `?`。
fn written(line: &Line) -> String {
    if line.confidence == Confidence::Likely && !line.speaker.ends_with('?') {
        format!("{}?", line.speaker)
    } else {
        line.speaker.clone()
    }
}
