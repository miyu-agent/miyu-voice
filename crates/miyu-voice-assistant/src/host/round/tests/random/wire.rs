//! 核心那一头：调用到了怎么做，推送怎么出去，在跑的一轮怎么往前走。

use serde_json::Value;

use super::core::{By, Core, Turn};
use super::{Do, Lane, World};

impl World {
    /// 调用到了核心：做完，回应隔一会儿到。
    pub(super) fn arrives(&mut self, todo: Do) {
        let back = self.random.within(1, 60);
        match todo {
            Do::Respond(respond) => {
                let at = self.at(&respond.session);
                let refused = self.random.chance(3);
                let events = (!refused).then(|| {
                    self.log.arrives(&respond, &self.cores[at]);
                    self.cores[at].respond(&respond)
                });
                self.pump(at);
                self.plan(back, move |world| {
                    world.feeds(move |host| host.responded(&respond, events));
                    world.back();
                });
            }
            Do::Interrupt { round, session } => {
                let at = self.at(&session);
                // 没打成的：回来了，那一轮还在跑。
                let works = !self.random.chance(1);
                self.log.stops(round, &self.cores[at], works);
                if works {
                    self.halts(at);
                }
                self.plan(back, World::back);
            }
            _ => {}
        }
    }

    /// 打断：平常当场结束；正在改文件的工具要停稳，过一会儿才结束。
    fn halts(&mut self, at: usize) {
        let core = &mut self.cores[at];
        let turn = core.running.as_ref().map(|one| one.id);
        if let Some(turn) = turn.filter(|_| core.settles()) {
            self.log.count("停稳了才结束");
            let after = self.random.within(1, 10_000);
            self.plan(after, move |world| {
                let running = world.cores[at].running.as_ref();
                if running.is_some_and(|one| one.id == turn) {
                    world.cores[at].end("interrupted", "module");
                    world.pump(at);
                }
            });
        } else {
            core.end("interrupted", "module");
            self.pump(at);
        }
    }

    pub(super) fn at(&self, session: &str) -> usize {
        self.cores
            .iter()
            .position(|one| one.name == session)
            .unwrap()
    }

    /// 现在的会话里出了一件事。
    pub(super) fn core(&mut self, event: impl FnOnce(&mut Core)) {
        let at = self.cores.len() - 1;
        event(&mut self.cores[at]);
        self.pump(at);
    }

    /// 推出去；新开的一轮排好它的第一步。
    fn pump(&mut self, at: usize) {
        for event in std::mem::take(&mut self.cores[at].pushes) {
            if event["kind"] == "turn.started" {
                let turn = event["turn"].as_u64().unwrap();
                let after = self.random.within(100, 3_000);
                self.plan(after, move |world| world.go(at, turn));
            }
            let session = self.cores[at].name.clone();
            self.push(session, event);
        }
    }

    fn push(&mut self, session: String, event: Value) {
        self.send(Lane::Push, 80, move |world| {
            world.log.count(if world.calling {
                "推送：回应还没到"
            } else {
                "推送：没有调用在路上"
            });
            world.host(move |host| host.pushed(&session, &event));
        });
    }

    /// 在跑的一轮往前走一步。
    fn go(&mut self, at: usize, turn: u64) {
        let core = &mut self.cores[at];
        let runs = |one: &&mut Turn| one.id == turn && !one.mute;
        let Some(running) = core.running.as_mut().filter(runs) else {
            return;
        };
        let compacts = running.by == By::Compaction;
        match self.random.within(0, 200) {
            0 => running.mute = true,
            1..4 => core.end("interrupted", "person"),
            4..12 => core.end("error", "module"),
            // 压缩的不写字，也不用工具。
            _ if compacts => core.finishes(Vec::new()),
            _ if core.returns() => {}
            12..90 => core.writes(),
            90..130 => {
                let all = ["web_search", "stay_silent", "say", "web_search", "shell"];
                let (from, many) = (self.random.within(0, 5), self.random.within(1, 3));
                let [from, many] = [from, many].map(|one| usize::try_from(one).unwrap());
                let tools = all.into_iter().skip(from).take(many);
                core.finishes(tools.collect());
            }
            _ => core.finishes(Vec::new()),
        }
        self.pump(at);
        let long = if self.random.chance(2) {
            100_000
        } else {
            2_000
        };
        let after = self.random.within(20, long);
        self.plan(after, move |world| world.go(at, turn));
    }
}
