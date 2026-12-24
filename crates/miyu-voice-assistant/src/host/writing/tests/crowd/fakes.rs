//! 「挤着来」的几样假的：随机数、头脑（把引擎交来的事排给调核心的那一头）、记录、嘴，和排着的一件件事。

use std::sync::{Arc, Mutex};

use serde_json::Value;
use voice_engine::{Brain, Clip, Entry, Heard, Line, Log, Mouth, Msg, Played, RoundState};
use voice_floor::Start;

use crate::host::writing::{Class, In};

/// 小的随机数（`SplitMix64`）。
pub(super) struct Rng(pub(super) u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 两头都算。
    pub(super) fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low + 1)
    }

    pub(super) fn chance(&mut self, percent: u64) -> bool {
        self.range(0, 99) < percent
    }
}

/// 引擎交出来的、要调核心的那一头照先后做的事（头脑的方法、记录里一轮到头）。
#[derive(Debug, Clone)]
pub(super) enum Order {
    Start(Start),
    /// 台本记下了一行。
    Record(String),
    Merge {
        round: u64,
        lines: Vec<String>,
        quiet: bool,
    },
    Interrupt(u64, Heard),
    Cancel(u64),
    Unsaid(u64, Vec<String>),
    Over(u64, bool),
    Invite(Vec<String>),
    Recall(String),
    Late(Vec<String>),
    Hushed,
}

pub(super) type Orders = Arc<Mutex<Vec<Order>>>;

pub(super) struct Head {
    pub(super) orders: Orders,
    pub(super) lines: u64,
}

impl Head {
    fn send(&self, order: Order) {
        self.orders.lock().unwrap().push(order);
    }
}

impl Brain for Head {
    fn record(&mut self, _line: &Line) -> String {
        self.lines += 1;
        let line = format!("L{}", self.lines);
        self.send(Order::Record(line.clone()));
        line
    }
    fn start(&mut self, start: &Start) {
        self.send(Order::Start(start.clone()));
    }
    fn merge(&mut self, round: u64, lines: &[String], quiet: bool) {
        let lines = lines.to_vec();
        self.send(Order::Merge {
            round,
            lines,
            quiet,
        });
    }
    fn interrupt(&mut self, round: u64, heard: &Heard) {
        self.send(Order::Interrupt(round, heard.clone()));
    }
    fn cancel(&mut self, round: u64) {
        self.send(Order::Cancel(round));
    }
    fn unsaid(&mut self, round: u64, texts: &[String]) {
        self.send(Order::Unsaid(round, texts.to_vec()));
    }
    fn invite(&mut self, ids: &[String]) {
        self.send(Order::Invite(ids.to_vec()));
    }
    fn recall(&mut self, id: &str) {
        self.send(Order::Recall(id.to_string()));
    }
    fn late(&mut self, ids: &[String]) {
        self.send(Order::Late(ids.to_vec()));
    }
    fn hushed(&mut self) {
        self.send(Order::Hushed);
    }
}

/// 记录：一轮到头交给调核心的那一头；开始播的句子是哪一轮的。
pub(super) struct Records {
    pub(super) orders: Orders,
    pub(super) saying: Arc<Mutex<Vec<(u64, String)>>>,
}

impl Log for Records {
    fn record(&mut self, entry: &Entry) {
        match entry {
            Entry::Round { round, state } if *state != RoundState::Started => {
                let cut = *state == RoundState::Interrupted;
                self.orders.lock().unwrap().push(Order::Over(*round, cut));
            }
            Entry::Saying { round, text, .. } => {
                self.saying.lock().unwrap().push((*round, text.clone()));
            }
            _ => {}
        }
    }
}

/// 嘴：叫停记下来，世界照它停。
pub(super) struct Lips(pub(super) Arc<Mutex<bool>>);

impl Mouth for Lips {
    fn play(&self, _clip: &Clip) -> Played {
        Played::Finished
    }
    fn set_volume(&self, _volume: f32) {}
    fn stop(&self) {
        *self.0.lock().unwrap() = true;
    }
    fn position(&self) -> Option<u64> {
        None
    }
}

/// 排着的一件。
#[derive(Debug, Clone)]
pub(super) enum Ev {
    /// 到引擎的心脏。
    Heart(Msg),
    /// 调核心的那一头做下一件。
    Desk,
    /// 直播包交来一条。
    Write(Class),
    /// 核心推来一条、开轮的回应、下一轮能开了。
    Push(Value),
    Answer(In),
    NextTurn,
    Hush,
    Scene,
    Clock,
}
