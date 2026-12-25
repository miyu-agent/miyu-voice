//! 规则（`rules`、`rules_later`、`foreign`）、这一周真实出过的问题（`week`）、随机的一整场（`random`）。

mod anew;
mod foreign;
mod patience;
mod random;
mod rules;
mod rules_later;
mod week;

use crate::{Action, Event, Outcome, Step, Turn};

/// 拿着钟的状态机：到点的事照 [`Turn::deadline`] 做。
#[derive(Default)]
struct Stage {
    turn: Turn,
    now: u64,
    voice: u64,
}

impl Stage {
    fn on(&mut self, event: Event) -> Vec<Action> {
        self.turn.handle(self.now, event)
    }

    /// 过了 `ms`。
    fn after(&mut self, ms: u64) -> Vec<Action> {
        let until = self.now + ms;
        let mut out = Vec::new();
        while let Some(at) = self.turn.deadline().filter(|at| *at <= until) {
            self.now = at;
            out.extend(self.on(Event::Tick));
        }
        self.now = until;
        out
    }

    fn voice(&mut self) -> Vec<Action> {
        self.voice += 1;
        self.on(Event::Voice { voice: self.voice })
    }

    fn hush(&mut self) -> Vec<Action> {
        self.on(Event::Hush { voice: self.voice })
    }

    fn unheard(&mut self) -> Vec<Action> {
        self.on(Event::Unheard { voice: self.voice })
    }

    /// 刚才那段人声认出来了，是主人说的 `id`。
    fn heard(&mut self, id: u64) -> Vec<Action> {
        self.on(heard(self.voice, id))
    }

    /// 主人说完一句，马上认出来了。
    fn says(&mut self, id: u64) -> Vec<Action> {
        let mut out = self.voice();
        out.extend(self.after(300));
        out.extend(self.hush());
        out.extend(self.after(200));
        out.extend(self.heard(id));
        out
    }

    fn coughs(&mut self) -> Vec<Action> {
        let mut out = self.voice();
        out.extend(self.after(200));
        out.extend(self.hush());
        out.extend(self.after(200));
        out.extend(self.unheard());
        out
    }

    fn text(&mut self, id: u64) -> Vec<Action> {
        self.on(Event::Text { id })
    }

    fn paid(&mut self, id: u64, name: &str) -> Vec<Action> {
        let names = vec![name.to_owned()];
        self.on(Event::Paid { id, names })
    }

    fn step(&mut self, round: u64, step: Step) -> Vec<Action> {
        self.on(Event::Round { round, step })
    }

    fn wrote(&mut self, round: u64, line: u64, text: &str) -> Vec<Action> {
        let text = text.to_owned();
        self.step(round, Step::Wrote { line, text })
    }

    fn read(&mut self, round: u64, line: u64) -> Vec<Action> {
        self.step(round, Step::Read { line })
    }

    /// 手上这一轮写一句、念完、结束。
    fn answers(&mut self, round: u64, text: &str) -> Vec<Action> {
        let mut out = self.wrote(round, 1, text);
        out.extend(self.step(round, Step::Ended));
        out.extend(self.after(1_500));
        out.extend(self.read(round, 1));
        out
    }
}

fn heard(voice: u64, id: u64) -> Event {
    Event::Heard {
        voice,
        id,
        owner: true,
        named: false,
        same: false,
        stop: false,
    }
}

/// 开一轮，里面不全是主人说的，没有要补的名字。
fn open(round: u64, items: &[u64]) -> Action {
    open_with(round, items, false, &[])
}

fn open_with(round: u64, items: &[u64], owner: bool, names: &[&str]) -> Action {
    Action::Open {
        round,
        items: items.to_vec(),
        owner,
        names: names.iter().map(|&name| name.to_owned()).collect(),
        unheard: Vec::new(),
    }
}

/// 上一次的回答被打断了，`unheard` 这几条又交给它。
fn again(round: u64, items: &[u64], unheard: &[u64], names: &[&str]) -> Action {
    let mut open = open_with(round, items, false, names);
    if let Action::Open { unheard: of, .. } = &mut open {
        *of = unheard.to_vec();
    }
    open
}

fn say(round: u64, line: u64) -> Action {
    Action::Say { round, line }
}

fn cut(round: u64, line: u64) -> Action {
    Action::Cut {
        round,
        line: Some(line),
        stopped: false,
    }
}

/// 让它停的；`line` 是停在哪一句。
fn stopped(round: u64, line: Option<u64>) -> Action {
    Action::Cut {
        round,
        line,
        stopped: true,
    }
}

fn interrupt(round: u64) -> Action {
    Action::Interrupt { round }
}

fn answered(id: u64) -> Action {
    settle(id, Outcome::Answered)
}

fn dropped(id: u64) -> Action {
    settle(id, Outcome::Dropped)
}

fn settle(id: u64, outcome: Outcome) -> Action {
    Action::Settle { id, outcome }
}
