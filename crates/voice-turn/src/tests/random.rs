//! 随机的一整场：一个假的宿主按时间排好人声、认字、弹幕、按键、外面开的轮和模型那一头，每走一步都对一遍不变的几条。

mod check;
mod note;

use std::collections::BTreeMap;

use check::Checks;

use crate::{Action, Event, Patience, State, Step, Turn};

/// 每一场走多少步、走几场：一共 24 万步。
const STEPS: usize = 40_000;
const SEEDS: u64 = 6;
/// 外面开的轮从这里往上编。
const OUTSIDE: u64 = 1 << 32;

/// 小小的随机数（SplitMix64）。
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    fn within(&mut self, from: u64, to: u64) -> u64 {
        from + self.next() % (to - from)
    }

    /// 一百次里有 `percent` 次。
    fn chance(&mut self, percent: u64) -> bool {
        self.within(0, 100) < percent
    }
}

/// 排好的一件事。
enum Due {
    Feed(Event),
    /// 模型那一头往前走一步。
    Go(u64),
    /// 并进去成没成。
    Reply(u64, u64),
    /// 第几次出声念完了。
    Played(u64),
    /// 外面又来了点什么。
    World,
}

struct Host {
    turn: Turn,
    now: u64,
    random: Random,
    due: BTreeMap<(u64, u64), Due>,
    order: u64,
    /// 内容、人声的编号。
    ids: u64,
    /// 没结束、没被打断的一轮。
    running: Option<u64>,
    /// 模型那一头真的开始写了；还没有的，外面可能抢先开一轮。
    begun: bool,
    /// 外面开过几轮。
    foreign: u64,
    lines: u64,
    working: bool,
    /// 第几次出声、是哪一轮的哪一句。
    playing: Option<(u64, u64, u64)>,
    plays: u64,
    checks: Checks,
    steps: usize,
    open: bool,
}

impl Host {
    fn new(seed: u64) -> Host {
        Host {
            turn: {
                let mut turn = Turn::default();
                // 一半的场次照直播的等法（规则 1）。
                if seed.is_multiple_of(2) {
                    turn.patience(Patience {
                        talk_ms: 4_000,
                        chat_ms: 1_000,
                    });
                }
                turn
            },
            now: 0,
            random: Random(seed),
            due: BTreeMap::new(),
            order: 0,
            ids: 0,
            running: None,
            begun: false,
            foreign: 0,
            lines: 0,
            working: false,
            playing: None,
            plays: 0,
            checks: Checks::patient(if seed.is_multiple_of(2) { 4_000 } else { 0 }),
            steps: 0,
            open: true,
        }
    }

    fn plan(&mut self, after: u64, due: Due) {
        self.order += 1;
        self.due.insert((self.now + after, self.order), due);
    }

    fn id(&mut self) -> u64 {
        self.ids += 1;
        self.ids
    }

    /// 走到下一件事；什么都没有了是假。
    fn walk(&mut self) -> bool {
        let next = self.due.keys().next().copied();
        let tick = self.turn.deadline();
        match (next, tick) {
            (None, None) => return false,
            // 钟有时候晚一点才到，也可能干脆让别的事先来。
            (_, Some(tick)) if next.is_none_or(|(at, _)| tick <= at) && !self.random.chance(5) => {
                self.now = self.now.max(tick);
                self.feed(Event::Tick);
            }
            (None, Some(tick)) => {
                self.now = self.now.max(tick) + self.random.within(0, 50);
                self.feed(Event::Tick);
            }
            (Some(key), _) => {
                self.now = self.now.max(key.0);
                if let Some(due) = self.due.remove(&key) {
                    self.happen(due);
                }
            }
        }
        true
    }

    fn happen(&mut self, due: Due) {
        match due {
            Due::Feed(event) => self.feed(event),
            Due::Go(round) => self.go(round),
            Due::Reply(round, id) => {
                let joined = self.running == Some(round);
                self.step(round, Step::Joined { id, joined });
            }
            Due::Played(play) => {
                if let Some((_, round, line)) = self.playing.take_if(|one| one.0 == play) {
                    self.step(round, Step::Read { line });
                }
            }
            Due::World if self.open => {
                self.world();
                let long = if self.random.chance(1) { 90_000 } else { 5_000 };
                let after = self.random.within(50, long);
                self.plan(after, Due::World);
            }
            Due::World => {}
        }
    }

    fn step(&mut self, round: u64, step: Step) {
        self.feed(Event::Round { round, step });
    }

    fn feed(&mut self, event: Event) {
        // 钟晚了：到点的事总是先补做，账也照这个先后记。
        if event != Event::Tick && self.turn.deadline().is_some_and(|at| at <= self.now) {
            self.feed(Event::Tick);
        }
        self.steps += 1;
        self.checks.before(self.now, &event);
        for action in self.turn.handle(self.now, event) {
            self.checks.action(self.now, &action, self.running);
            self.act(&action);
        }
        let playing = self.playing.map(|(_, round, line)| (round, line));
        let idle = self.turn.state() == State::Listen;
        self.checks.after(self.now, playing, idle);
    }

    fn act(&mut self, action: &Action) {
        match *action {
            Action::Open { round, .. } => {
                assert_eq!(self.running, None, "一次只有一轮");
                assert_eq!(self.playing, None, "开始想的时候没有在念");
                self.running = Some(round);
                self.begun = false;
                self.working = false;
                let after = self.random.within(100, 3_000);
                self.plan(after, Due::Go(round));
            }
            // 那一头刚好自己结束、到点的打断才补做，是会有的；还没开始写就让给外面那一轮的，停的不是外面那一轮。
            Action::Interrupt { round } => {
                let foreign = self.running.is_some_and(|one| one > OUTSIDE);
                assert!(foreign || self.running.is_none_or(|one| one == round));
                self.running.take_if(|one| *one == round);
            }
            Action::Join { round, id } => {
                let after = self.random.within(1, 300);
                self.plan(after, Due::Reply(round, id));
            }
            Action::Say { round, line } => {
                assert_eq!(self.playing, None, "一次只念一句");
                self.plays += 1;
                self.playing = Some((self.plays, round, line));
                let left_ms = self.random.within(200, 4_000);
                self.plan(left_ms, Due::Played(self.plays));
                if self.random.chance(80) {
                    self.checks.ends = Some(self.now + left_ms);
                    let step = Step::Reading { line, left_ms };
                    self.plan(0, Due::Feed(Event::Round { round, step }));
                }
            }
            Action::Hush => assert!(self.playing.take().is_some(), "停的是正在念的"),
            Action::Cut { .. } | Action::Settle { .. } => {}
        }
    }

    /// 模型那一头：写一句、用工具、结束、不说、出错。
    fn go(&mut self, round: u64) {
        let running = self.running == Some(round);
        self.begun |= running;
        if !running && self.random.chance(70) {
            return;
        }
        let kind = self.random.within(0, 100);
        let ends = kind >= 55;
        let step = match kind {
            // 做的时候写好的，还没报就作废了。
            0..40 if self.checks.is_at_work(round) && self.random.chance(20) => Step::Scrapped,
            0..40 => {
                self.lines += 1;
                let text = self
                    .checks
                    .line(round, |percent| self.random.chance(percent));
                let line = self.lines;
                self.checks.wrote.insert((round, line), text.clone());
                Step::Wrote { line, text }
            }
            40..55 => Step::Working,
            55..80 => Step::Ended,
            80..90 => Step::Silent,
            _ => Step::Failed,
        };
        // 已经打断了的，晚到的也照样报进来。
        if running && ends {
            self.running = None;
        }
        self.working |= step == Step::Working;
        self.step(round, step);
        if self.running == Some(round) {
            let longest = if self.working { 60_000 } else { 2_000 };
            let after = self.random.within(20, longest);
            self.plan(after, Due::Go(round));
        }
    }

    fn world(&mut self) {
        let id = self.id();
        match self.random.within(0, 1_000) {
            0..400 => self.speech(),
            400..760 => self.feed(Event::Text { id }),
            760..800 => self.outside(id),
            800..940 => {
                let names = [vec![], vec![format!("甲{id}乙")]];
                let names = names[usize::from(self.random.chance(90))].clone();
                self.feed(Event::Paid { id, names });
            }
            // 来一条弹幕，接着一直有人说话：一句一两秒，当中停一停。
            940..950 => {
                self.feed(Event::Text { id });
                let mut at = 0;
                for _ in 0..12 {
                    let (voice, id) = (self.id(), self.id());
                    let long = self.random.within(300, 1_500);
                    self.plan(at, Due::Feed(Event::Voice { voice }));
                    self.plan(at + long, Due::Feed(Event::Hush { voice }));
                    let heard = Event::Heard {
                        voice,
                        id,
                        owner: true,
                        named: false,
                        same: false,
                        stop: false,
                    };
                    self.plan(at + long + 300, Due::Feed(heard));
                    at += long + self.random.within(400, 3_000);
                }
            }
            950..960 => {
                for _ in 0..90 {
                    let id = self.id();
                    let paid = self.random.chance(40);
                    self.feed(if paid {
                        let names = vec![format!("甲{id}乙")];
                        Event::Paid { id, names }
                    } else {
                        Event::Text { id }
                    });
                }
            }
            960..975 => self.feed(Event::Stop),
            975..990 => self.feed(Event::Talk),
            _ => self.feed(Event::Scene),
        }
    }

    /// 外面开了一轮：核心一次只跑一轮，手上那一轮真的在写的时候不会有。
    fn outside(&mut self, id: u64) {
        // 到点的事先补做：可能正好在这时开了一轮。
        self.feed(Event::Tick);
        if self.running.is_some() && self.begun {
            return;
        }
        self.foreign += 1;
        let round = OUTSIDE + self.foreign;
        let old = self.running.replace(round);
        self.begun = true;
        self.working = false;
        let after = self.random.within(20, 3_000);
        self.plan(after, Due::Go(round));
        let owner = self.random.chance(40);
        self.feed(Event::Foreign { round, id, owner });
        // 安静期里当场不要的：手上还没开始写的那一轮接着来。
        if self.running.is_none() && self.turn.state() == State::Think {
            self.running = old;
            self.begun = false;
        }
    }

    /// 一段人声，和它认出来的（也可能一直没有结果）。
    fn speech(&mut self) {
        let (voice, id) = (self.id(), self.id());
        let long = self.random.within(50, 2_500);
        self.plan(0, Due::Feed(Event::Voice { voice }));
        self.plan(long, Due::Feed(Event::Hush { voice }));
        let known = self.random.within(long.saturating_sub(300), long + 4_000);
        let event = match self.random.within(0, 100) {
            0..10 => return,
            10..45 => Event::Unheard { voice },
            _ => Event::Heard {
                voice,
                id,
                owner: self.random.chance(60),
                named: self.random.chance(20),
                same: self.random.chance(10),
                stop: self.random.chance(3),
            },
        };
        self.plan(known, Due::Feed(event));
    }
}

#[test]
fn a_random_evening_never_breaks_what_must_hold() {
    let mut steps = 0;
    for seed in 1..=SEEDS {
        let mut host = Host::new(seed);
        host.plan(0, Due::World);
        while host.steps < STEPS {
            assert!(host.walk());
        }
        // 外面不再来了：走到没有事为止，不会一直转，也不剩没有结局的。
        host.open = false;
        let limit = host.steps + 2_000;
        while host.walk() {
            assert!(host.steps < limit, "停不下来");
        }
        assert_eq!(host.turn.state(), State::Listen);
        host.checks.finish();
        steps += host.steps;
        println!("{seed}: {}", host.checks.summary());
    }
    assert!(steps >= 200_000);
}
