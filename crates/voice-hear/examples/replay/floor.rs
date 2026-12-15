//! 回放的另一种输出（施工 LV-2）：把片段、识别出来的文字、「对谁说」的判断连在一起，一行一条。
//!
//! 每个片段当成「说了一句」交给 `voice_floor::Whom`：说话人是花名册里的名字或者 `#n`，认不出的记 `?`；只有把握是
//! 「确定」的算把握够。回放里没有声音上的名字检测，AI 的名字（`--name`，可以写多个，可以不写）按识别出来的文字兜底找。
//! 回放里没有 AI 说话、没有文字参与者、没有「对它说」的开关，所以只有第 2、5、6 条规则可能命中。

use std::io::Write;

use serde_json::{Value, json};
use voice_floor::{Basis, Config, Input, Source, To, Utterance, Whom, named};
use voice_hear::{Confidence, Piece};

pub struct Floor {
    whom: Whom,
    names: Vec<String>,
    out: Box<dyn Write>,
}

impl Floor {
    pub fn new(names: Vec<String>, out: Box<dyn Write>) -> Floor {
        Floor {
            whom: Whom::new(Config::default()),
            names,
            out,
        }
    }

    /// 一个片段和它的文字：判一次，写一行。
    pub fn piece(&mut self, piece: &Piece, text: Option<&str>) -> Result<(), String> {
        let speaker = piece
            .speaker
            .as_ref()
            .map_or_else(|| "?".to_string(), ToString::to_string);
        let utterance = Utterance {
            speaker: speaker.clone(),
            confident: piece.confidence == Confidence::Sure,
            start: ms(piece.start),
            end: ms(piece.end),
            text: text.map(str::to_string),
            named: text.is_some_and(|text| named(text, &self.names)),
            source: Source::Room,
        };
        let named = utterance.named;
        let verdict = self
            .whom
            .feed(Input::Utterance(utterance))
            .ok_or("an utterance got no verdict")?;
        let (to, post): (&str, Value) = match &verdict.to {
            To::Ai => ("ai", Value::Null),
            To::Post { id, from } => ("post", json!({"id": id, "from": from})),
            To::Other => ("other", Value::Null),
            To::Unsure => ("unsure", Value::Null),
        };
        let basis = match &verdict.basis {
            Basis::Address => json!({"rule": "address"}),
            Basis::Name => json!({"rule": "name"}),
            Basis::Reply { question, lone } => {
                json!({"rule": "reply", "question": question, "lone": lone})
            }
            Basis::Resemble { ratio } => json!({"rule": "resemble", "ratio": ratio}),
            Basis::Alternation { with, turns } => {
                json!({"rule": "alternation", "with": with, "turns": turns})
            }
            Basis::Nothing => json!({"rule": "nothing"}),
        };
        let line = json!({
            "start": seconds(piece.start),
            "end": seconds(piece.end),
            "speaker": speaker,
            "confidence": match piece.confidence {
                Confidence::Sure => "sure",
                Confidence::Likely => "likely",
                Confidence::Unsure => "unsure",
            },
            "tail": piece.tail,
            "text": text,
            "named": named,
            "to": to,
            "post": post,
            "basis": basis,
            "second_voice": self.whom.second_voice(ms(piece.end)),
        });
        writeln!(self.out, "{line}").map_err(|error| error.to_string())
    }

    pub fn flush(&mut self) -> Result<(), String> {
        self.out.flush().map_err(|error| error.to_string())
    }
}

/// 采样位置转成毫秒（16 kHz：一毫秒 16 个采样）。
fn ms(position: u64) -> u64 {
    position / 16
}

#[expect(clippy::cast_precision_loss, reason = "录音的长度换成秒")]
fn seconds(position: u64) -> f64 {
    position as f64 / 16_000.0
}
