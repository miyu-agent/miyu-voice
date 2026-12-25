//! 随机的一整场：真的 `voice-turn` 说什么时候开、并、停，假的核心一次跑一轮（`core`）。引擎叫的、核心推来的、画面、钟排进同一条
//! 队，一件一件做；调用、回应、推送、报回去的事各走各的路，快慢都是随机的：推送在回应以前还是以后到、外面的轮插在哪里都有。
//! 每走一步都对一遍（`log`）。

pub(crate) mod core;
mod log;
mod wire;

use std::collections::{BTreeMap, VecDeque};

use voice_turn::{Action, Event, State, Step, Turn};

use self::core::Core;
use self::log::Log;
use super::{Do, Open, Rounds, Tell};

/// 每一场至少交进去多少件事、走几场。
const STEPS: usize = 40_000;
const SEEDS: u64 = 6;

/// 小小的随机数（SplitMix64）。
pub(crate) struct Random(pub(crate) u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    pub(crate) fn within(&mut self, from: u64, to: u64) -> u64 {
        from + self.next() % (to - from)
    }

    /// 一百次里有 `percent` 次。
    pub(crate) fn chance(&mut self, percent: u64) -> bool {
        self.within(0, 100) < percent
    }
}

type Job = Box<dyn FnOnce(&mut World)>;

/// 同一条路上的照先后到。
#[derive(Clone, Copy)]
enum Lane {
    /// 引擎叫宿主。
    Down,
    /// 宿主报引擎。
    Up,
    /// 核心推来的。
    Push,
}

struct World {
    random: Random,
    now: u64,
    order: u64,
    due: BTreeMap<(u64, u64), Job>,
    lanes: [u64; 3],
    turn: Turn,
    rounds: Rounds,
    /// 一个会话一个，最后一个是现在的。
    cores: Vec<Core>,
    /// 排着的一条队；手上这一件交回来、还没做的；有一次调用没回来。
    queue: VecDeque<Job>,
    todos: VecDeque<Do>,
    calling: bool,
    /// 钟排进去了，还没轮到。
    ticking: bool,
    ids: u64,
    /// 还没有结局的每一条内容：记在哪个会话、第几号。
    lines: BTreeMap<u64, (usize, u64)>,
    playing: Option<(u64, u64, u64)>,
    steps: usize,
    open: bool,
    log: Log,
}

impl World {
    fn new(seed: u64) -> World {
        let mut world = World {
            random: Random(seed),
            now: 0,
            order: 0,
            due: BTreeMap::new(),
            lanes: [0; 3],
            turn: Turn::default(),
            rounds: Rounds::default(),
            cores: Vec::new(),
            queue: VecDeque::new(),
            todos: VecDeque::new(),
            calling: false,
            ticking: false,
            ids: 0,
            lines: BTreeMap::new(),
            playing: None,
            steps: 0,
            open: true,
            log: Log::default(),
        };
        world.scene();
        world.plan(0, World::outside);
        world
    }

    fn plan(&mut self, after: u64, job: impl FnOnce(&mut World) + 'static) {
        self.order += 1;
        let at = (self.now + after, self.order);
        self.due.insert(at, Box::new(job));
    }

    /// 在 `lane` 上隔一会儿到，不超过前面的。
    fn send(&mut self, lane: Lane, most: u64, job: impl FnOnce(&mut World) + 'static) {
        let after = self.random.within(0, most);
        let last = &mut self.lanes[lane as usize];
        *last = (*last).max(self.now + after);
        let after = *last - self.now;
        self.plan(after, job);
    }

    fn id(&mut self) -> u64 {
        self.ids += 1;
        self.ids
    }

    /// 走到下一件事；什么都没有了是假。
    fn walk(&mut self) -> bool {
        let next = self.due.keys().next().map(|key| key.0);
        let turn = self.turn.deadline();
        let rounds = self.rounds.deadline().filter(|_| !self.ticking);
        let Some(at) = [next, turn, rounds].into_iter().flatten().min() else {
            return false;
        };
        self.now = self.now.max(at);
        if turn == Some(at) {
            self.engine(Event::Tick);
        } else if rounds == Some(at) {
            self.ticking = true;
            self.queue(|world| {
                world.ticking = false;
                if world.rounds.deadline().is_some_and(|at| at <= world.now) {
                    // 等满了的都是真的还在跑的：结束了、也都看到了的不该白等一分钟。
                    let core = world.cores.last().unwrap();
                    let coming = world.lanes[Lane::Push as usize] >= world.now;
                    let coming = coming || !world.queue.is_empty();
                    assert!(core.running.is_some() || coming, "白等了");
                    world.log.count("等满了");
                }
                world.feeds(Rounds::tick);
            });
        } else if let Some((_, job)) = self.due.pop_first() {
            job(self);
        }
        true
    }

    /// 走到没有事为止。
    fn walk_out(&mut self) {
        let limit = self.steps + 5_000;
        while self.walk() {
            assert!(self.steps < limit, "停不下来");
        }
    }

    // ---- 引擎那一头 ----

    fn engine(&mut self, event: Event) {
        for action in self.turn.handle(self.now, event) {
            match action {
                Action::Open {
                    round,
                    items,
                    owner,
                    ..
                } => {
                    self.log.opened(round);
                    let now = self.cores.len() - 1;
                    let here = |id: &u64| (self.lines[id].0 == now).then_some(self.lines[id].1);
                    let open = Open {
                        round,
                        lines: items.iter().filter_map(here).collect(),
                        note: "note".into(),
                        tail: true,
                        direct: owner,
                    };
                    self.down(now, round, move |host| host.open(open));
                }
                Action::Interrupt { round } => {
                    self.log.interrupted(round);
                    self.send(Lane::Down, 30, move |world| {
                        world.queue(move |world| {
                            world.log.gone(round);
                            world.feeds(move |host| host.interrupt(round));
                        });
                    });
                }
                Action::Join { round, id } => {
                    let (at, seq) = self.lines[&id];
                    self.down(at, round, move |host| host.join(round, id, seq, false));
                }
                Action::Say { round, line } => {
                    let play = self.id();
                    self.playing = Some((play, round, line));
                    let long = self.random.within(200, 3_000);
                    self.plan(long, move |world| world.played(play));
                }
                Action::Hush => self.playing = None,
                Action::Cut { .. } => {}
                Action::Settle { id, .. } => {
                    assert!(self.lines.remove(&id).is_some(), "{id} 只有一个结局");
                }
            }
        }
    }

    /// 引擎叫宿主：照第 `at` 个会话的行。换过来以后才轮到的，行号都对不上了，报没成。
    fn down(&mut self, at: usize, round: u64, event: impl FnOnce(&mut Rounds) + 'static) {
        self.send(Lane::Down, 30, move |world| {
            world.queue(move |world| {
                if at + 1 == world.cores.len() {
                    world.feeds(event);
                } else {
                    let tell = Tell::Failed;
                    world.send(Lane::Up, 30, move |world| world.told(round, tell));
                }
            });
        });
    }

    fn played(&mut self, play: u64) {
        if let Some((_, round, line)) = self.playing.take_if(|one| one.0 == play) {
            let step = Step::Read { line };
            self.engine(Event::Round { round, step });
        }
    }

    /// 会话里记下一条，交给引擎的编号。
    fn records(&mut self) -> u64 {
        let id = self.id();
        let seq = self.cores.last_mut().unwrap().next();
        self.lines.insert(id, (self.cores.len() - 1, seq));
        id
    }

    /// 换会话：宿主换好了，再告诉引擎。
    fn scene(&mut self) {
        self.queue(|world| {
            let name = format!("s{}", world.cores.len());
            world.log.switched();
            world.cores.push(Core::new(name.clone()));
            world.feeds(move |host| host.switch(Some(name)));
            world.queue.push_front(Box::new(|world| {
                world.send(Lane::Up, 30, |world| world.engine(Event::Scene));
            }));
        });
    }

    /// 外面又来了点什么。
    fn outside(&mut self) {
        if !self.open {
            return;
        }
        match self.random.within(0, 1_000) {
            0..450 => {
                let voice = self.id();
                self.engine(Event::Voice { voice });
                let long = self.random.within(50, 2_000);
                self.plan(long, move |world| world.engine(Event::Hush { voice }));
                let known = long + self.random.within(1, 1_500);
                self.plan(known, move |world| world.heard(voice));
            }
            450..700 => {
                let id = self.records();
                self.engine(Event::Text { id });
            }
            700..760 => {
                let id = self.records();
                let names = vec!["念不到的名字".to_string()];
                self.engine(Event::Paid { id, names });
            }
            760..960 => {
                let typed = self.random.chance(30);
                self.core(|core| core.arrives(typed));
            }
            960..970 => self.core(Core::compacts),
            970..985 => self.engine(Event::Stop),
            985..997 => self.engine(Event::Talk),
            _ => self.scene(),
        }
        let after = self.random.within(20, 6_000);
        self.plan(after, World::outside);
    }

    fn heard(&mut self, voice: u64) {
        if self.random.chance(20) {
            return self.engine(Event::Unheard { voice });
        }
        let event = Event::Heard {
            voice,
            id: self.records(),
            owner: self.random.chance(70),
            named: self.random.chance(20),
            same: self.random.chance(10),
            stop: self.random.chance(2),
        };
        self.engine(event);
    }

    // ---- 宿主 ----

    /// 排进那一条队。
    fn queue(&mut self, job: impl FnOnce(&mut World) + 'static) {
        self.queue.push_back(Box::new(job));
        self.serves();
    }

    fn host(&mut self, event: impl FnOnce(&mut Rounds) + 'static) {
        self.queue(move |world| world.feeds(event));
    }

    /// 一件一件做：手上这一件都做完了，才取下一件；调用没回来就等着。
    fn serves(&mut self) {
        while !self.calling {
            if let Some(todo) = self.todos.pop_front() {
                self.does(todo);
            } else if let Some(job) = self.queue.pop_front() {
                job(self);
            } else {
                break;
            }
        }
    }

    fn feeds(&mut self, event: impl FnOnce(&mut Rounds)) {
        self.steps += 1;
        self.todos.extend(self.rounds.at(self.now, event));
    }

    fn does(&mut self, todo: Do) {
        match todo {
            Do::Look { round, .. } => {
                let at = self.cores.len() - 1;
                let after = self.random.within(0, 1_500);
                let some = self.random.chance(70);
                self.plan(after, move |world| {
                    let seq = world.cores[at].next();
                    world.host(move |host| host.looked(round, some.then_some(seq)));
                });
            }
            Do::Tell { round, tell } => {
                // 序号、核心的轮号各个会话各编各的：照宿主现在跟着的那个会话认。
                let session = self.rounds.session.as_deref().unwrap_or_default();
                let at = self.at(session);
                self.log.told(round, &tell, &self.cores[at]);
                self.send(Lane::Up, 30, move |world| world.told(round, tell));
            }
            Do::Respond(_) | Do::Interrupt { .. } => {
                self.calling = true;
                self.log.issued(&todo, &self.cores);
                // 偶尔很久才到，队里排着的都跟着晚。
                let slow = if self.random.chance(1) { 80_000 } else { 60 };
                let after = self.random.within(1, slow);
                self.plan(after, move |world| world.arrives(todo));
            }
            Do::Fetch { .. } => {}
        }
    }

    fn back(&mut self) {
        self.calling = false;
        self.serves();
    }

    fn told(&mut self, round: u64, tell: Tell) {
        let step = match tell {
            Tell::Foreign { seq, owner } => {
                let id = self.id();
                self.lines.insert(id, (self.cores.len() - 1, seq));
                return self.engine(Event::Foreign { round, id, owner });
            }
            Tell::Text(text) => {
                let line = self.id();
                Step::Wrote { line, text }
            }
            Tell::Next => return,
            Tell::Working => Step::Working,
            Tell::Joined { id, joined } => Step::Joined { id, joined },
            Tell::Silent => Step::Silent,
            Tell::Ended => Step::Ended,
            Tell::Failed => Step::Failed,
            Tell::Stopped => return self.engine(Event::Stop),
        };
        self.engine(Event::Round { round, step });
    }
}

#[test]
fn a_random_evening_never_writes_two_rounds_at_once() {
    let mut steps = 0;
    for seed in 1..=SEEDS {
        let mut world = World::new(seed);
        while world.steps < STEPS {
            assert!(world.walk());
        }
        // 外面不再来了：走到没有事为止，不会一直转。
        world.open = false;
        world.walk_out();
        if world.turn.state() == State::Work && world.cores.last().unwrap().hangs() {
            // 主人要它做的活没有时限：工具一直不回来的，只有「让它停」停得下。
            world.engine(Event::Stop);
            world.walk_out();
        }
        assert_eq!(world.turn.state(), State::Listen);
        assert!(world.lines.is_empty(), "{:?} 没有结局", world.lines);
        world.log.finish(&world.cores, &world.rounds);
        steps += world.steps;
        println!("{seed}: {}", world.log.summary());
    }
    println!("一共交进去 {steps} 件事");
    assert!(steps >= 200_000);
}
