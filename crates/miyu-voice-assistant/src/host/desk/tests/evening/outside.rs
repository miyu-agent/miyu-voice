//! 外面来的、核心在跑的一轮怎么往前走、收尾的账。

use std::collections::BTreeMap;
use std::sync::mpsc::sync_channel;

use serde_json::Value;
use voice_engine::{Control, Msg, Piece, RoundState, Written};
use voice_hear::{Confidence, Who};
use voice_turn::State;

use super::super::scene::request;
use super::core::{HOME, LIVE};
use super::{Item, Kind, SPOKEN, Text, Work, World};

impl World {
    /// 外面又来了点什么。
    pub(super) fn outside(&mut self) {
        if !self.open {
            return;
        }
        let mut after = self.random.within(20, 6_000);
        match self.random.within(0, 1_000) {
            0..450 => after += self.speaks(),
            450..700 => self.writes(Kind::Chat),
            700..760 => self.writes(Kind::Paid),
            760..800 => self.writes(Kind::Typed),
            800..960 => {
                let typed = self.random.chance(30);
                let name = self.session;
                let mut sims = self.sims.lock().unwrap();
                sims.cores.get_mut(name).unwrap().arrives(typed);
                drop(sims);
                self.pump();
            }
            960..975 => self.hears(Msg::Control(Control::Stop)),
            975..990 => self.hears(Msg::Control(Control::Talk(true))),
            _ => self.scene(),
        }
        self.plan(after, World::outside);
    }

    /// 一段人声，照听的那一头先后来；长的当中停一下又接着说。交回多久以后才有下一段。
    fn speaks(&mut self) -> u64 {
        let ms = self.random.within(100, 4_000);
        let (start, end) = (self.now, self.now + ms);
        let mut heard = Vec::new();
        if ms >= 300 {
            heard.push((300, Msg::Onset { at: start }));
            heard.push((ms + 100, Msg::Pause { at: end }));
        }
        if ms > 2_000 && self.random.chance(50) {
            let at = start + 700;
            heard.push((800, Msg::Pause { at }));
            let again = 800 + self.random.within(50, 500);
            heard.push((again, Msg::Resume { at: start + again }));
        }
        let owner = self.random.chance(60);
        let piece = Piece {
            start,
            end,
            audio: vec![0.1; 16],
            speaker: Some(Who::Named(if owner { "阿青" } else { "小林" }.to_string())),
            confidence: Confidence::Sure,
        };
        heard.push((ms + 600, Msg::Piece(piece)));
        heard.push((ms + 600, Msg::Quiet { at: end }));
        for (after, msg) in heard {
            self.plan(after, move |world| world.hears(msg));
        }
        ms + 600
    }

    /// 直播包交来一条：先记进会话，再交给宿主、引擎。换场景换到一半的时候它还没有新的会话。
    fn writes(&mut self, kind: Kind) {
        if self.switching {
            return;
        }
        let name = self.session;
        let id = self
            .sims
            .lock()
            .unwrap()
            .cores
            .get_mut(name)
            .unwrap()
            .next();
        let item = Item {
            kind,
            msg: format!("m{id}"),
            named: self.random.chance(10),
            pressed: false,
            unheard: false,
            waited: 0,
        };
        self.queue.push_back(Work::Text(Text {
            session: name.to_string(),
            seq: id,
            item,
            owner: kind == Kind::Typed,
        }));
        self.book.lock().unwrap().items.insert(id);
        // 写出来的字里有会话的名字：念得到的、念不到的各一半。
        let who = if self.random.chance(50) {
            name
        } else {
            "云朵"
        };
        self.hears(Msg::Written(match kind {
            Kind::Paid => Written::Paid {
                id,
                names: vec![who.to_string()],
            },
            Kind::Typed => Written::Owner {
                id,
                text: "我打的字".to_string(),
            },
            _ => Written::Chat {
                id,
                text: "一条弹幕".to_string(),
            },
        }));
    }

    fn scene(&mut self) {
        if std::mem::replace(&mut self.switching, true) {
            return;
        }
        self.count("换场景");
        let on = self.session == HOME;
        self.session = if on { LIVE } else { HOME };
        let session = if on { LIVE } else { "" };
        let (reply, _) = sync_channel(1);
        let request = request(on, session, "fake-live");
        self.queue.push_back(Work::Scene { request, reply });
    }

    // ---- 核心 ----

    /// 核心要推的都推出去；新开的一轮排好它的第一步，要停稳的过一会儿才结束。
    pub(super) fn pump(&mut self) {
        let mut sims = self.sims.lock().unwrap();
        let halting = std::mem::take(&mut sims.halting);
        let each = sims.cores.iter_mut();
        let pushes: Vec<(&'static str, Vec<Value>)> = each
            .map(|(name, core)| (*name, std::mem::take(&mut core.pushes)))
            .collect();
        drop(sims);
        for (name, turn) in halting {
            let after = self.random.within(1, 10_000);
            self.plan(after, move |world| {
                let mut sims = world.sims.lock().unwrap();
                let core = sims.cores.get_mut(name).unwrap();
                if core.running.as_ref().is_some_and(|one| one.id == turn) {
                    core.end("interrupted", "module");
                }
                drop(sims);
                world.pump();
            });
        }
        for (name, events) in pushes {
            for event in events {
                if event["kind"] == "turn.started" {
                    let turn = event["turn"].as_u64().unwrap();
                    let after = self.random.within(100, 3_000);
                    self.plan(after, move |world| world.goes(name, turn));
                }
                self.push = self.push.max(self.now + self.random.within(0, 80));
                let session = name.to_string();
                // 只推现在订着的会话，这里两个都推：不是现在的要由宿主认出来。
                self.plan(self.push - self.now, move |world| {
                    world.queue.push_back(Work::Pushed { session, event });
                });
            }
        }
    }

    /// 在跑的一轮往前走一步。
    fn goes(&mut self, name: &'static str, turn: u64) {
        let step = self.random.within(0, 200);
        let (from, many) = (self.random.within(0, 4), self.random.within(1, 3));
        let [from, many] = [from, many].map(|one| usize::try_from(one).unwrap());
        let mut sims = self.sims.lock().unwrap();
        let core = sims.cores.get_mut(name).unwrap();
        let running = core.running.as_mut();
        let Some(running) = running.filter(|one| one.id == turn && !one.mute) else {
            return;
        };
        match step {
            0 => running.mute = true,
            1..4 => core.end("interrupted", "person"),
            4..12 => core.end("error", "module"),
            _ if core.returns() => {}
            12..90 => core.writes(),
            90..130 => {
                let all = ["web_search", "stay_silent", "web_search", "shell"];
                core.finishes(all.into_iter().skip(from).take(many).collect());
            }
            _ => core.finishes(Vec::new()),
        }
        drop(sims);
        self.pump();
        let long = if self.random.chance(2) {
            100_000
        } else {
            2_000
        };
        let after = self.random.within(20, long);
        self.plan(after, move |world| world.goes(name, turn));
    }

    // ---- 收尾 ----

    /// 走到没有事为止。
    pub(super) fn walk_out(&mut self) {
        let limit = self.steps + 5_000;
        while self.walk() {
            assert!(self.steps < limit, "停不下来");
        }
    }

    pub(super) fn finish(&mut self) {
        assert_eq!(self.heart.state(), State::Listen, "卡住了");
        assert!(!self.desk.rounds.busy(), "{:?}", self.desk.rounds);
        assert!(self.desk.lines.is_empty(), "{:?}", self.desk.lines);
        let held = self.heart.held();
        let left = (held.speech, held.given, held.clips, held.chats);
        assert_eq!(left, (0, 0, 0, 0));
        let sims = self.sims.lock().unwrap();
        let (wrong, returned) = (sims.wrong, sims.returned);
        drop(sims);
        let mut book = self.book.lock().unwrap();
        book.counts.insert("停错了外面刚开的", wrong as u64);
        book.counts.insert("换回来时旧的还没停稳", returned as u64);
        assert!(book.items.is_empty(), "{:?} 没有结局", book.items);
        for round in &book.opened {
            let states = book.states.get(round).map_or(&[][..], Vec::as_slice);
            // 安静期里来的外面开的一轮当场打断，不算开始过。
            let refused = *round >= crate::host::round::FOREIGN && states.is_empty();
            let ended = states.len() == 2 && states[0] == RoundState::Started;
            assert!(refused || ended, "第 {round} 轮：{states:?}");
        }
        // 没有回的文字各推了一次。换会话的那一刻引擎刚好答完的，宿主先推了「换走了」：只许多出这一种。
        let dropped = self.dropped.lock().unwrap();
        let mut pushed = BTreeMap::new();
        for event in dropped.iter().filter(|event| event["kind"] == "dropped") {
            let (seq, why) = (event["seq"].as_u64().unwrap(), &event["why"]);
            assert!(seq < SPOKEN);
            assert_eq!(pushed.insert(seq, why), None, "{seq} 推了两次");
        }
        for seq in &book.lost {
            assert!(pushed.remove(seq).is_some(), "{seq} 没有推 `dropped`");
        }
        assert!(pushed.values().all(|why| *why == "switched"), "{pushed:?}");
        book.counts.insert("换走时刚好答完", pushed.len() as u64);
    }
}
