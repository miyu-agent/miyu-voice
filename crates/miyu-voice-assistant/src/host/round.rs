//! 核心那一头的一轮（施工 LV-91，替下 `writing/`）：照「什么时候说」（`voice-turn`）说的开轮、并进、打断，把核心
//! 推来的事换成那一轮的事报回去。纯逻辑：不看钟、不调核心。
//!
//! 核心推来的、引擎要做的、画面、钟都排进 `Desk` 的同一条队，由它一个线程照先后交进来；交回的 [`Do`] 照先后做，
//! `session.respond` 一回来就把结果交 [`Rounds::responded`]，都做完了才取下一件：看到一条推送时，以前做的调用都知道结果了。推送
//! 那一头不能有上限，也不能等：miyu-ext 由一个线程一条条交推送（收回应的是读 stdin 的另一个线程，不会互相等），等的话后面的推送、
//! 改了的设置全压住；满了就丢的话，少一条 `turn.ended` 这里就一直等。
//!
//! 核心一个会话一次只跑一轮；有一轮在跑的时候来开轮，它会把那几条并进去。所以这里保证：
//!
//! 1. 打断的那一轮真的停了（它的 `turn.ended` 到了）才开下一轮。打断的调用回来了不算：正在改文件的工具要停稳，核心先回了话，过
//!    一会儿才结束那一轮。打断用那一轮自己的会话。
//! 2. 还在等画面、等别的轮停的时候被打断：不开了。开轮的调用回来了、还没看到落在哪一轮就被打断：看到了再打断，不会打错。
//! 3. 外面开的轮（子代理的回报、主人在网页上打的字）在跑：等它结束才开。开轮的调用回来以后才看到外面先开了一轮的：`voice-turn`
//!    一收到外面开的就作废正在想的，所以这一轮报出错，它要回的由外面开的那一轮接着等、接着念。
//! 4. 旧的轮晚到的事不理，照核心的轮号认。
//! 5. 并进去得晚、核心为它另开了一轮的：算同一轮，后一轮结束了才报。
//!
//! 约定：`voice-turn` 开下一轮以前先打断手上的；没打断成的不用报，等它自己结束或者等满 [`IDLE_MS`]。每一轮最后恰好报一个结束
//! （[`Tell::Ended`]、[`Tell::Silent`]、[`Tell::Failed`]、[`Tell::Stopped`]），[`Rounds::interrupt`] 打断的不报。

use std::collections::BTreeSet;

use serde_json::Value;
use voice_engine::Thought;

use super::turns::Turns;

mod types;

pub use types::{Do, Open, Respond, Tell};

/// 多久没有核心的事件，就当这一轮不会回了。有工具在跑的不算，已经去打断的照算。
pub const IDLE_MS: u64 = 60_000;
/// 一轮的 `to` 里最多几条（核心收 64 条，画面占一条）。
pub const LINES_MAX: usize = 63;
/// 外面开的轮从这里往上编，和 `voice-turn` 自己开的不重。
pub const FOREIGN: u64 = 1 << 32;
/// 人要的压缩单开的一轮：不说话，只等它结束，不报给引擎，也不去停它。
const QUIET: u64 = 0;
/// 记着多少条当过触发的、主人打的字。
const SEQS_MAX: usize = 4_096;

/// 手上的一轮。
#[derive(Debug, Default)]
struct Running {
    round: u64,
    /// 它最近的一个核心的轮，结束了、还有下一个的也留着；还没看到的没有。
    turn: Option<u64>,
    /// 核心收下了、还没看到落在哪一轮的调用，每一次的 `events`：里面有一个是那个 `turn.started`、`turn.joined` 的序号。
    landing: Vec<Vec<u64>>,
    /// 最近一次有它的事的时刻。
    touched: u64,
    /// 几个工具在跑。
    tools: usize,
    /// 打断了，或者报过结束了。
    void: bool,
    /// 去停过了。
    stopping: bool,
    /// 它最近写的一条回答里调了 `stay_silent`。
    silent: bool,
}

/// 核心那一头的轮：等着开的、手上的最多各一个。
#[derive(Debug, Default)]
pub struct Rounds {
    now: u64,
    session: Option<String>,
    turns: Turns,
    waiting: Option<Open>,
    /// 等着开的那一轮的画面，拿到的在里面；还没回来的没有。
    look: Option<Vec<u64>>,
    running: Option<Running>,
    /// 当过触发的：再放进 `to` 核心不收。
    used: BTreeSet<u64>,
    /// 主人在网页、终端里打的字。
    typed: BTreeSet<u64>,
    foreign: u64,
    out: Vec<Do>,
}

impl Rounds {
    /// 此刻 `now`（毫秒，只往前走）来了一件事（`event` 里叫下面的一个方法），交回要做的几件；开轮、并进的至多一件，在最后。
    pub fn at(&mut self, now: u64, event: impl FnOnce(&mut Rounds)) -> Vec<Do> {
        self.now = now;
        event(self);
        self.advance();
        std::mem::take(&mut self.out)
    }

    /// 有一轮等着开、在写。
    #[must_use]
    pub fn busy(&self) -> bool {
        self.waiting.is_some() || self.running.is_some()
    }

    /// 最晚什么时候要叫一次 [`Rounds::tick`]。
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        let running = self.running.as_ref();
        let timed = running.filter(|one| one.tools == 0 || one.stopping);
        timed.map(|one| one.touched + IDLE_MS)
    }

    /// 到点的事：一直没有动静的那一轮不等了。到点了要排在队里已经有的后面叫：前面可能就有它的事。
    pub fn tick(&mut self) {
        if self.deadline().is_some_and(|at| at <= self.now) {
            self.leave();
        }
    }

    /// 换了会话（没有开成的是空的）：以前的都不管了，手上的当出错报。
    pub fn switch(&mut self, session: Option<String>) {
        if let Some(waiting) = self.waiting.take() {
            self.tell(waiting.round, Tell::Failed);
        }
        self.leave();
        self.turns.follow(session.as_deref().unwrap_or_default());
        self.session = session;
        self.used.clear();
        self.typed.clear();
    }

    /// 开一轮：先要画面。
    pub fn open(&mut self, open: Open) {
        let round = open.round;
        if self.session.is_none() {
            return self.tell(round, Tell::Failed);
        }
        let to = open.lines.clone();
        self.out.push(Do::Look { round, to });
        (self.waiting, self.look) = (Some(open), None);
    }

    /// 画面回来了；没有的、拿不到的是空的。
    pub fn looked(&mut self, round: u64, look: Option<u64>) {
        if self.waiting.as_ref().is_some_and(|one| one.round == round) {
            self.look = Some(look.into_iter().collect());
        }
    }

    /// 把会话里的 `seq` 并进这一轮；`id` 照原样报回去。
    pub fn join(&mut self, round: u64, id: u64, seq: u64, direct: bool) {
        let own = self.running.as_ref();
        let joined = own.is_some_and(|one| one.round == round && !one.void);
        if !joined || self.used.contains(&seq) {
            // 当过触发的，它在会话里已经看得到了。
            return self.tell(round, Tell::Joined { id, joined });
        }
        self.respond(Respond {
            round,
            to: vec![seq],
            direct,
            join: Some(id),
            ..Respond::default()
        });
    }

    /// 打断这一轮。
    pub fn interrupt(&mut self, round: u64) {
        self.waiting.take_if(|one| one.round == round);
        if let Some(running) = self.running.as_mut().filter(|one| one.round == round) {
            running.void = true;
        }
    }

    /// 能往下走的往下走：停下不要了的，开等着的一轮。
    fn advance(&mut self) {
        if let Some(running) = &self.running {
            if running.void && running.landing.is_empty() {
                self.stop();
            }
        } else if let Some(look) = self.look.take()
            && let Some(open) = self.waiting.take()
        {
            self.begin(open, look);
        }
    }

    // ---- 开轮、并进 ----

    fn begin(&mut self, open: Open, look: Vec<u64>) {
        let mut lines = open.lines;
        lines.retain(|seq| !self.used.contains(seq));
        // 放不下的是最早的几条，会话里照样看得到。
        lines.drain(..lines.len().saturating_sub(LINES_MAX));
        let bare = lines.is_empty();
        let round = open.round;
        self.running = Some(Running {
            round,
            ..Running::default()
        });
        self.respond(Respond {
            round,
            to: look.into_iter().chain(lines).collect(),
            tail: (open.tail && !bare).then(|| open.note.clone()),
            fact: bare.then_some(open.note),
            direct: open.direct && !bare,
            ..Respond::default()
        });
    }

    fn respond(&mut self, mut respond: Respond) {
        keep(&mut self.used, respond.to.iter().copied());
        respond.session = self.session.clone().unwrap_or_default();
        self.out.push(Do::Respond(respond));
    }

    /// `asked` 回来了：回应里的 `events`；没有收下的是空的。
    pub fn responded(&mut self, asked: &Respond, events: Option<Vec<u64>>) {
        let joined = events.is_some();
        if let Some(id) = asked.join {
            self.tell(asked.round, Tell::Joined { id, joined });
        }
        if let Some(running) = &mut self.running {
            running.touched = self.now;
            running.landing.extend(events);
        }
        if !joined {
            self.used.retain(|seq| !asked.to.contains(seq));
            // 没并进去，`voice-turn` 就当这一轮结束了：真的停下它，不然卡在工具里的会一直占着。
            self.settle(Tell::Failed);
            self.running.take_if(|_| asked.join.is_none());
        }
    }

    // ---- 结束 ----

    /// 报手上那一轮的结束，之后它就不要了。
    fn settle(&mut self, how: Tell) {
        self.report(how);
        if let Some(running) = &mut self.running {
            running.void = true;
        }
    }

    /// 手上那一轮当出错，去停它，不等了。
    fn leave(&mut self) {
        self.settle(Tell::Failed);
        self.stop();
        self.running = None;
    }

    /// 去停手上那一轮，只去一次。
    fn stop(&mut self) {
        let stops = |one: &&mut Running| one.round != QUIET && !one.stopping;
        if let Some(running) = self.running.as_mut().filter(stops) {
            (running.stopping, running.touched) = (true, self.now);
            let session = self.session.clone().unwrap_or_default();
            let round = running.round;
            self.out.push(Do::Interrupt { round, session });
        }
    }

    /// 报手上那一轮的一件事；已经不要了的不报。
    fn report(&mut self, tell: Tell) {
        let its = |one: &&Running| !one.void && one.round != QUIET;
        if let Some(running) = self.running.as_ref().filter(its) {
            self.tell(running.round, tell);
        }
    }

    fn tell(&mut self, round: u64, tell: Tell) {
        self.out.push(Do::Tell { round, tell });
    }

    // ---- 核心推来的 ----

    /// 核心推来的一条事件（`event` 推送的 `session`、`event`）。
    pub fn pushed(&mut self, session: &str, event: &Value) {
        if self.session.as_deref() != Some(session) {
            return;
        }
        let kind = event["kind"].as_str().unwrap_or_default();
        if kind == "message.user" && event["body"]["venue"]["ambient"] != true && by_person(event) {
            keep(&mut self.typed, event["seq"].as_u64());
        }
        let Some(turn) = event["turn"].as_u64() else {
            return;
        };
        if kind == "turn.started" || kind == "turn.joined" {
            // 开它的也记：回报、打的字不是旁听的，放进 `to` 核心不收。
            let many = event["body"]["triggers"].as_array().into_iter().flatten();
            let seqs = many.chain([&event["body"]["trigger"]]);
            keep(&mut self.used, seqs.filter_map(Value::as_u64));
            let seq = event["seq"].as_u64().unwrap_or_default();
            let its = |events: &mut Vec<u64>| events.contains(&seq);
            if let Some(running) = &mut self.running
                && running.landing.extract_if(.., its).count() > 0
            {
                running.turn = Some(turn);
                self.turns.adopt(turn, running.round);
            }
        }
        let thought = self.turns.event(session, event);
        if kind == "turn.started" {
            self.started(turn, event);
        } else {
            self.goes(turn, kind, thought, event);
        }
    }

    /// 核心开始了一轮：手上那一轮在等的就是它，不然是外面开的。
    fn started(&mut self, turn: u64, event: &Value) {
        if let Some(of) = self.turns.round_for(turn) {
            // 手上那一轮在等的，或者接着它开的；接着早就不要了的一轮开的不管。
            if let Some(running) = self.running.as_mut().filter(|one| one.round == of) {
                (running.turn, running.touched) = (Some(turn), self.now);
            }
            return;
        }
        let seq = event["body"]["trigger"].as_u64();
        if seq.is_none() && self.running.is_some() {
            // 压缩的，手上正等着别的。
            return;
        }
        // 手上那一轮还没看到落在哪里，或者核心回它并进去的话的就是这一轮。
        let began = self.running.as_ref().is_some_and(|one| one.turn.is_some());
        self.settle(if began { Tell::Ended } else { Tell::Failed });
        self.foreign += u64::from(seq.is_some());
        let round = seq.map_or(QUIET, |_| FOREIGN + self.foreign);
        self.turns.adopt(turn, round);
        self.running = Some(Running {
            round,
            turn: Some(turn),
            landing: self.running.take().unwrap_or_default().landing,
            touched: self.now,
            ..Running::default()
        });
        if let Some(seq) = seq {
            let owner = self.typed.contains(&seq);
            self.tell(round, Tell::Foreign { seq, owner });
        }
    }

    /// 核心的 `turn` 往前走了一步。
    fn goes(&mut self, turn: u64, kind: &str, thought: Option<Thought>, event: &Value) {
        let its = |one: &&mut Running| one.turn == Some(turn);
        let Some(running) = self.running.as_mut().filter(its) else {
            return;
        };
        running.touched = self.now;
        for sent in self.turns.take_voices() {
            let session = self.session.clone().unwrap_or_default();
            self.out.push(Do::Fetch { session, sent });
        }
        let body = &event["body"];
        match (kind, thought) {
            (_, Some(Thought::Text { text, .. })) => self.report(Tell::Text(text)),
            ("message.assistant", _) => {
                // 调了哪几个工具这时才知道。
                let blocks = body["blocks"].as_array().into_iter().flatten();
                let tools = blocks.filter(|block| block["type"] == "tool_call");
                let names: Vec<&Value> = tools.map(|tool| &tool["name"]).collect();
                running.tools = names.len();
                running.silent = names.iter().any(|name| **name == "stay_silent");
                self.report(Tell::Next);
                if names.iter().any(|name| **name != "stay_silent") {
                    self.report(Tell::Working);
                }
            }
            ("tool.result", _) => running.tools = running.tools.saturating_sub(1),
            ("turn.ended", ended) => {
                running.tools = 0;
                // 后面还有的：核心为并进去得晚的话马上另开一轮；收下了、还没看到落在哪里的。
                let last = ended.is_some() && running.landing.is_empty();
                let how = match body["reason"].as_str() {
                    Some("completed") if running.silent => Tell::Silent,
                    Some("completed" | "step_limit") => Tell::Ended,
                    Some("interrupted") if by_person(event) => Tell::Stopped,
                    _ => Tell::Failed,
                };
                if last || how == Tell::Stopped {
                    self.settle(how);
                }
                self.running.take_if(|_| last);
            }
            _ => {}
        }
    }
}

/// 记下几个序号，太多的丢最早的。
fn keep(seqs: &mut BTreeSet<u64>, more: impl IntoIterator<Item = u64>) {
    seqs.extend(more);
    while seqs.len() > SEQS_MAX {
        seqs.pop_first();
    }
}

/// 本人做的，或者带 `owner` 的外部身份。
fn by_person(event: &Value) -> bool {
    let by = &event["by"];
    by["kind"] == "person" || (by["kind"] == "external" && by["owner"] == true)
}

#[cfg(test)]
pub(crate) mod tests;
