//! 「挤着来」的世界：虚的钟，三头（引擎的心脏、调核心的那一头、假的核心）之间的事照先后排着，各有随机的耽搁。

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};

use voice_engine::{Control, EngineConfig, Heart, Msg, Piece, Spoken};
use voice_floor::{Kind, Reason, Written};
use voice_hear::{Confidence, Who};

use super::core::{FakeCore, Request};
use super::fakes::{Ev, Head, Lips, Order, Orders, Records, Rng};
use super::speech::Speech;
use crate::host::desk::brain::text_seqs;
use crate::host::engine::kind;
use crate::host::writing::{Class, Do, In, Text, Why, Writing};

pub(super) struct World {
    pub(super) rng: Rng,
    pub(super) now: u64,
    pub(super) scheduled: BTreeMap<(u64, u64), Ev>,
    pub(super) order: u64,
    pub(super) heart: Heart,
    pub(super) writing: Writing,
    pub(super) core: FakeCore,
    pub(super) orders: Orders,
    pub(super) desk: VecDeque<Order>,
    /// 两条照先后走的路，上一件什么时候到。
    pub(super) heart_free: u64,
    pub(super) desk_free: u64,
    pub(super) saying: Arc<Mutex<Vec<(u64, String)>>>,
    pub(super) stopped: Arc<Mutex<bool>>,
    pub(super) playing: Option<(u64, u64)>,
    pub(super) sentence_round: BTreeMap<u64, u64>,
    /// 场控的轮回的是哪几条文字、收住了的轮、最近一次请来的几条。
    pub(super) rounds: BTreeMap<u64, (Reason, Vec<u64>)>,
    pub(super) cancelled: BTreeSet<u64>,
    pub(super) invited: BTreeMap<String, Vec<u64>>,
    pub(super) accepted: Vec<u64>,
    pub(super) said: BTreeSet<u64>,
    pub(super) dropped: BTreeMap<u64, (Why, usize)>,
    /// 一句没播就被「让它停」、换场景打断了的那一轮回的几条。
    pub(super) cut: BTreeSet<u64>,
    pub(super) speech: Speech,
    pub(super) found: Vec<String>,
    pub(super) late: usize,
    pub(super) cut_before_playing: usize,
    pub(super) together: usize,
    pub(super) recalls: usize,
    pub(super) recalls_of_open_rounds: usize,
    pub(super) refused: usize,
    /// 在认的几段话，各是什么时候说完的；最近交来的那一段什么时候说完的；普通的文字的行号。
    pub(super) recognizing: BTreeMap<u64, u64>,
    pub(super) piece_end: u64,
    pub(super) plain: BTreeSet<String>,
}

impl World {
    pub(super) fn new(seed: u64) -> World {
        let (orders, saying, stopped): (Orders, _, _) =
            (Arc::default(), Arc::default(), Arc::default());
        let config = EngineConfig {
            names: vec!["小满".to_string()],
            seed,
            ..EngineConfig::default()
        };
        let heart = Heart::new(
            config,
            Box::new(Head {
                orders: Arc::clone(&orders),
                lines: 0,
            }),
            Arc::new(Lips(Arc::clone(&stopped))),
            Box::new(Records {
                orders: Arc::clone(&orders),
                saying: Arc::clone(&saying),
            }),
            Box::new(crate::host::parts::speakable),
        );
        World {
            rng: Rng(seed ^ 0xC0DE),
            now: 0,
            scheduled: BTreeMap::new(),
            order: 0,
            heart,
            // 一半的世界里场景给得了画面（施工 LV-79）。
            writing: {
                let mut writing = super::super::with(crate::host::writing::Limits::default());
                writing.set_look(seed % 2 == 1);
                writing
            },
            core: FakeCore::default(),
            orders,
            desk: VecDeque::new(),
            heart_free: 0,
            desk_free: 0,
            saying,
            stopped,
            playing: None,
            sentence_round: BTreeMap::new(),
            rounds: BTreeMap::new(),
            cancelled: BTreeSet::new(),
            invited: BTreeMap::new(),
            accepted: Vec::new(),
            said: BTreeSet::new(),
            dropped: BTreeMap::new(),
            cut: BTreeSet::new(),
            speech: Speech::default(),
            found: Vec::new(),
            late: 0,
            cut_before_playing: 0,
            together: 0,
            recalls: 0,
            recalls_of_open_rounds: 0,
            refused: 0,
            recognizing: BTreeMap::new(),
            piece_end: 0,
            plain: BTreeSet::new(),
        }
    }

    pub(super) fn at(&mut self, at: u64, ev: Ev) {
        self.order += 1;
        self.scheduled.insert((at, self.order), ev);
    }

    /// 交给心脏的：路上耽搁一点，照先后。
    fn send_heart(&mut self, msg: Msg) {
        self.heart_free = self.heart_free.max(self.now + self.rng.range(0, 8));
        self.at(self.heart_free, Ev::Heart(msg));
    }

    /// 剧本：到 `end` 为止，主播说话、弹幕、快捷键、换场景。`calm`：疏一些，文字多半是普通的。
    pub(super) fn script(&mut self, end: u64, calm: bool) {
        let mut at = 0;
        while at < end {
            // 有时一句接一句（施工 LV-83）。
            at += if self.rng.chance(25) {
                self.rng.range(200, 2_500)
            } else {
                self.rng.range(200, if calm { 25_000 } else { 9_000 })
            };
            let length = self.rng.range(150, 6_000);
            self.at(at, Ev::Heart(Msg::Onset { at }));
            self.at(at + length + 300, Ev::Heart(Msg::Quiet { at: at + length }));
            let speaker = if self.rng.chance(80) {
                "阿青"
            } else {
                "小林"
            };
            self.at(
                at + length + 300,
                Ev::Heart(Msg::Piece(Piece {
                    start: at,
                    end: at + length,
                    audio: vec![0.1; 16],
                    speaker: Some(Who::Named(speaker.to_string())),
                    confidence: Confidence::Sure,
                })),
            );
            at += length + 400;
        }
        let mut at = 0;
        while at < end {
            at += self.rng.range(0, if calm { 25_000 } else { 9_000 });
            let class = match self.rng.range(0, 19) {
                0..=13 => Class::Plain,
                14..=19 if calm && self.rng.chance(70) => Class::Plain,
                14..=15 => Class::Named,
                16..=17 => Class::Paid,
                _ => Class::Owner,
            };
            self.at(at, Ev::Write(class));
        }
        for _ in 0..self.rng.range(0, 3) {
            let at = self.rng.range(0, end);
            let ev = match self.rng.range(0, 3) {
                0 | 1 => Ev::Hush,
                2 => Ev::Scene,
                _ => Ev::Heart(Msg::Control(Control::Address(true))),
            };
            self.at(at, ev);
        }
        self.at(1_000, Ev::Clock);
    }

    /// 走到 `until`。
    pub(super) fn run(&mut self, until: u64) {
        loop {
            let next = self.scheduled.keys().next().map(|(at, _)| *at);
            let due = self.heart.deadline();
            let (at, ev) = match (next, due) {
                (Some(at), due) if at <= until && due.is_none_or(|due| at <= due) => {
                    let Some(((at, _), ev)) = self.scheduled.pop_first() else {
                        break;
                    };
                    (at, ev)
                }
                (_, Some(due)) if due <= until => (due, Ev::Heart(Msg::Tick)),
                _ => break,
            };
            self.now = self.now.max(at);
            self.event(ev);
            self.check_overlap();
        }
    }

    fn event(&mut self, ev: Ev) {
        match ev {
            Ev::Heart(msg) => {
                match &msg {
                    Msg::Piece(piece) => self.piece_end = piece.end,
                    Msg::Transcribed { piece, .. } => {
                        self.recognizing.remove(piece);
                    }
                    Msg::Written(written) if written.kind == Kind::Plain => {
                        self.plain.insert(written.id.clone());
                    }
                    _ => {}
                }
                if let Msg::Mouth(Spoken::Ended { id }) = &msg {
                    self.playing.take_if(|(playing, _)| playing == id);
                }
                self.step(msg);
            }
            Ev::Desk => self.desk(),
            Ev::Write(class) => self.write(class),
            Ev::Push(mut event) => {
                if self.core.push(&mut event) {
                    let ended = event["kind"] == "turn.ended";
                    self.feed(In::Event {
                        session: super::super::MAIN.to_string(),
                        event,
                    });
                    if ended {
                        self.at(self.now, Ev::NextTurn);
                    }
                }
            }
            Ev::Answer(answer) => self.feed(answer),
            Ev::NextTurn => {
                for (after, event) in self.core.start_next(&mut self.rng) {
                    self.at(self.now + after, Ev::Push(event));
                }
            }
            // 「让它停」：先收在写的回答，再交引擎（`Service::hush`）。
            Ev::Hush => {
                self.speech.hushed();
                self.feed(In::Hush);
                self.send_heart(Msg::Control(Control::Hush));
            }
            // 换场景：在写的回答先换，过一会儿引擎才换，那时再清一次（`Service::switched`）。
            Ev::Scene => {
                let main = || Some(super::super::MAIN.to_string());
                self.speech.switched();
                self.feed(In::Switch { main: main() });
                for _ in 0..self.rng.range(0, 2) {
                    self.write(Class::Plain);
                }
                self.send_heart(Msg::Control(Control::Switch {
                    plain_after: Some(0),
                    speak_max: None,
                }));
                self.feed(In::Switch { main: main() });
            }
            Ev::Clock => {
                self.feed(In::Tick);
                self.at(self.now + 1_000, Ev::Clock);
            }
        }
    }

    fn write(&mut self, class: Class) {
        let seq = self.core.next();
        let text = Text {
            seq,
            class,
            msg: Some(format!("m{seq}")),
        };
        match self.writing.text(self.now, text) {
            Ok(todos) => {
                self.accepted.push(seq);
                self.send_heart(Msg::Written(Written {
                    id: format!("T{seq}"),
                    from: "观众".to_string(),
                    text: "随便说点什么".to_string(),
                    kind: kind(class),
                }));
                self.apply(todos);
            }
            Err(_) => self.refused += 1,
        }
    }

    pub(super) fn feed(&mut self, input: In) {
        let todos = self.writing.handle(self.now, input);
        self.apply(todos);
    }

    /// 在写的回答交回的事：交引擎的、调核心的、推字幕的。
    fn apply(&mut self, todos: Vec<Do>) {
        for todo in todos {
            println!("{} DO {todo:?}", self.now);
            self.speech_do(&todo);
            match todo {
                Do::Think(thought) => self.send_heart(Msg::Brain(thought)),
                Do::Ready { id } => self.send_heart(Msg::Ready { id }),
                Do::Withdraw { id } => self.send_heart(Msg::Withdraw { id }),
                Do::Follow { id, class } => self.send_heart(Msg::Follow {
                    id,
                    kind: kind(class),
                }),
                // 画面（施工 LV-79）：过一会儿回来，有时没有；有的先记进会话（占一个序号）。
                Do::Look { job, .. } => {
                    let look = self.rng.chance(60).then(|| self.core.next());
                    let at = self.now + self.rng.range(0, 1_500);
                    self.at(at, Ev::Answer(In::Looked { job, look }));
                }
                Do::Respond {
                    job,
                    mut to,
                    look,
                    msgs,
                    ask,
                    round,
                    join,
                    ..
                } => {
                    let texts: Vec<u64> = msgs
                        .iter()
                        .filter_map(|msg| msg.strip_prefix('m')?.parse().ok())
                        .collect();
                    for seq in &texts {
                        if self.said.contains(seq) || self.dropped.contains_key(seq) {
                            self.found.push(format!(
                                "{}: {seq} written again after it settled",
                                self.now
                            ));
                        }
                    }
                    let facts = self.core.next();
                    if join {
                        let request = Request {
                            job,
                            round,
                            to,
                            ask,
                            facts,
                            texts,
                        };
                        match self.core.join(request) {
                            // 会话里的先后：这一条一定排在那一轮结束的前面。
                            Some(event) => self.feed(In::Event {
                                session: super::super::MAIN.to_string(),
                                event,
                            }),
                            None => self.at(self.now + 5, Ev::NextTurn),
                        }
                        continue;
                    }
                    self.together += usize::from(texts.len() > 1);
                    let known = to
                        .iter()
                        .all(|seq| !self.accepted.contains(seq) || texts.contains(seq));
                    assert!(known, "`to` {to:?} without its numbers {msgs:?}");
                    // 核心照序号排，触发条是最新的那一条：有画面的就是画面。
                    to.extend(look);
                    to.sort_unstable();
                    let refused = self.rng.chance(4);
                    let request = Request {
                        job,
                        round,
                        to,
                        ask,
                        facts,
                        texts,
                    };
                    let ok = !refused && self.core.respond(request.clone());
                    if !ok && !refused {
                        self.found
                            .push(format!("{}: the core refused {request:?}", self.now));
                    }
                    if ok {
                        self.at(self.now + 5, Ev::NextTurn);
                    } else {
                        self.speech_refused(round);
                    }
                    let answer = In::Responded {
                        job,
                        ok,
                        events: vec![facts],
                    };
                    self.at(self.now + 3, Ev::Answer(answer));
                }
                Do::Interrupt { .. } => self.interrupt(),
                Do::Dropped { seq, why } => {
                    self.late += usize::from(why == Why::Late);
                    self.dropped.entry(seq).or_insert((why, 0)).1 += 1;
                }
                Do::Note(_) | Do::Voice { .. } | Do::Fetch { .. } | Do::Cleared { .. } => {}
            }
        }
    }

    /// 打断核心在跑的那一轮。
    fn interrupt(&mut self) {
        if let Some(event) = self.core.interrupt() {
            self.feed(In::Event {
                session: super::super::MAIN.to_string(),
                event,
            });
            self.at(self.now + 20, Ev::NextTurn);
        }
    }

    /// 走一步心脏，做它交回的活，把头脑的事排给调核心的那一头。
    fn step(&mut self, msg: Msg) {
        let mut hushed = matches!(msg, Msg::Control(Control::Hush | Control::Switch { .. }));
        let jobs = self.heart.step(self.now, msg);
        if std::mem::take(&mut *self.stopped.lock().unwrap())
            && let Some((id, _)) = self.playing.take()
        {
            self.scheduled.retain(
                |_, ev| !matches!(ev, Ev::Heart(Msg::Mouth(Spoken::Ended { id: of })) if *of == id),
            );
            self.at(self.now, Ev::Heart(Msg::Mouth(Spoken::Stopped { id })));
        }
        for job in jobs {
            self.job(job);
        }
        let orders = std::mem::take(&mut *self.orders.lock().unwrap());
        for order in orders {
            println!("{} ORDER {order:?}", self.now);
            if !self.speech_order(&order) {
                continue;
            }
            match &order {
                Order::Hushed => hushed = true,
                Order::Start(start) => {
                    let seqs = self.seqs(&start.lines);
                    self.rounds.insert(start.round, (start.reason, seqs));
                }
                Order::Invite(ids) => {
                    self.check_heard(ids);
                    self.invited.insert(ids[0].clone(), text_seqs(ids));
                }
                Order::Recall(_) => self.recalls += 1,
                Order::Over(round, true) if hushed => {
                    let seqs = self.rounds.get(round).map(|(_, seqs)| seqs.clone());
                    for seq in seqs.unwrap_or_default() {
                        if !self.said.contains(&seq) {
                            self.cut_before_playing += 1;
                            self.cut.insert(seq);
                        }
                    }
                }
                _ => {}
            }
            self.desk.push_back(order);
            self.desk_free = self.desk_free.max(self.now + self.rng.range(0, 25));
            self.at(self.desk_free, Ev::Desk);
        }
        let saying = std::mem::take(&mut *self.saying.lock().unwrap());
        for (round, text) in saying {
            self.speech_said(round, &text);
            let seqs = self.rounds.get(&round).map(|(_, seqs)| seqs.clone());
            self.said.extend(seqs.unwrap_or_default());
        }
    }

    /// 一轮回的文字：请来的一个单位的后续照那一次请的几条（`TalkBrain::seqs` 同样的规则）。
    fn seqs(&self, lines: &[String]) -> Vec<u64> {
        if let [line] = lines
            && let Some((unit, _)) = line.split_once('+')
            && let Some(seqs) = self.invited.get(unit)
        {
            return seqs.clone();
        }
        text_seqs(lines)
    }
}
