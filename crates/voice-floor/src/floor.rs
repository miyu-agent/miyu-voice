//! 场控（施工 LV-3）：管话语权的确定性状态机。同一时刻话语权只属于人、AI，或者没有人；它决定什么时候让 AI 说、说之前
//! 停多久、什么时候让它停。
//!
//! 场控自己不看钟、不起线程、不做任何输入输出：调用者交「现在的毫秒数」和一个事件给 [`Floor::handle`]，拿回一串动作；
//! [`Floor::deadline`] 说下一次需要被叫醒的时刻，调用者到点交一个 [`Event::Tick`]。间隔在范围里随机取，随机数由种子决定，
//! 同一个种子、同一串事件，动作完全相同。
//!
//! 「播这一句」只有一个出口（`gap.rs` 的 `release`），间隔在那里按间隔表统一算：打断、「让它停」、过期、不说话之后都一样，
//! 没有绕过去的路径。一轮里排着的句子在场控里，到了时候才一句一句交给播放，所以播放那一头同一时刻最多只有一句。
//! 一轮最多说多久的闸（施工 LV-23、LV-25，`cap.rs`）也在交出下一句以前看：一句播完、这一轮说够了，或者下一句播了会超，
//! 排着的不再播。
//!
//! 文字交来先等着，场上空了（AI 说完了、没有别的在排）才请宿主写（施工 LV-70，`ask.rs`）：写一条、说一条，不先写好存着；普通的
//! 另外先让主播一步，写的时候、播以前主播又说话了就收回，等太久的不回。
//!
//! 请了的、宿主建的后续是一个个单位（施工 LV-36，`units.rs`）：排进它那一类的队（付费的一个队，点名和普通的一个队），宿主报好了
//! 才能开，一个单位一轮；同一类照进队的先后，队头没好就等；排着的单位、文字单位的轮里排着的句子都不因为等久了丢掉。
//!
//! 被人声打断的轮（施工 LV-47，`park.rs`）：文字单位、补上名字、人对 AI 说话的轮不作废，留着（被打断的那一句和后面的都在），
//! 等打断它的那句话的结果：没有字的照平常开一轮的条件再接着说；有字的作废，听过以后再开一轮决定接着说什么（施工 LV-76，
//! `cutoff.rs`）。「让它停」、换会话、收住、打开「对它说」（施工 LV-69）、普通的和点名的留得太久（施工 LV-70）也作废。
//!
//! 人一开口就停（施工 LV-62，`onset.rs`）：能留着的轮正在播一句、剩下的不少于 500 毫秒时，开口的那一刻就停下这一句（放回排着的
//! 最前面），不再压低着接着播；人声攒够 `cut_after` 再留着这一轮，没攒够（短的一声）就在人声结束以后从这一句的开头接着播。

mod ask;
mod cap;
mod config;
mod cutoff;
mod gap;
mod onset;
mod park;
mod revise;
mod rng;
mod round;
mod start;
mod switch;
mod thanks;
mod types;
mod units;
mod voice;

#[cfg(test)]
mod property;
#[cfg(test)]
mod stage;
#[cfg(test)]
mod tests;

use std::collections::VecDeque;

pub use config::{FloorConfig, Span};
pub use types::{
    Action, Event, Judged, Kind, Mode, Note, Odd, Previous, Reached, Reason, Row, Sentence,
    Situation, Start, State, Took, What, Why, Written,
};

use cutoff::Said;
use onset::Stopped;
use park::Gate;
use rng::Rng;
use round::Round;
use start::Pending;

/// 排着的最多留几个：付费的单位、点名和普通的单位各 64 个，等着并进的「人对 AI 说的话」、要补上名字的付费文字各 64 条；
/// 满了丢最早的（记一笔）。
pub const POSTS_MAX: usize = 64;
/// 一轮里排着的句子最多几句：64，满了以后来的交「没说出来」。
pub const QUEUE_MAX: usize = 64;
/// 一轮记着的完整播完的句子、回的行最多几个：256。
pub const DONE_MAX: usize = 256;
/// 一条付费文字最多带几个必须说到的词：8。
pub const WORDS_MAX: usize = 8;
/// 一句的文字、一轮播出去的文字最多留多少个字（致谢检查用）：一句 1024，一轮 4096。
pub const SENTENCE_TEXT_MAX: usize = 1024;
/// 见 [`SENTENCE_TEXT_MAX`]。
pub const SPOKEN_TEXT_MAX: usize = 4096;
/// 最近播完、停掉的句子编号最多记几个（认出「同一句播完两次」）：16。
pub const RECENT_MAX: usize = 16;
/// 交一个事件以后，内部最多推几步（防止写错的条件来回推不停）。
const PUMP_MAX: usize = 32;

/// 场控。
#[derive(Debug, Clone)]
pub struct Floor {
    config: FloorConfig,
    rng: Rng,
    /// 见过的最晚的时间。
    now: u64,
    /// 头一个事件的时间：「安静了很久」从这里起算。
    born: Option<u64>,
    mode: Mode,
    /// 正在说的人声；没有人在说是 `None`。
    voice: Option<Voice>,
    /// 人声上一次结束的时刻（人声真实的，施工 LV-6）。
    voice_end: Option<u64>,
    /// 判断到了的话里结束得最晚的那一句的结束时刻（施工 LV-70）：请宿主写普通的文字以前，最近那次人声的话要有结果。
    judged_to: u64,
    /// 压低着音量没有。
    ducked: bool,
    /// 正在播的那一句。
    playing: Option<Playing>,
    /// AI 上一句播完（或者被停下）的时间、是哪一轮的、那一轮到那时一共说了多久。
    ai_end: Option<AiEnd>,
    /// 最近播完、停掉的句子编号。
    recent: VecDeque<u64>,
    /// 正在跑的那一轮。
    round: Option<Round>,
    /// 被人声打断、留着的轮（施工 LV-47）：一类最多一个，照留下的先后。
    parked: Vec<Round>,
    /// 留着的轮在等打断它的那句话的结果（施工 LV-47）；没有留着的轮是 `None`。
    gate: Option<Gate>,
    /// 最近听到的几句有字的话（施工 LV-76）：打断它的那句话有没有字、是哪几行。
    heard: VecDeque<Said>,
    /// 最近一次接着说的是哪一轮（施工 LV-47）：它的下一句不按同一轮的 0 间隔。
    resumed: Option<u64>,
    /// 人一开口就停下的那一句（施工 LV-62）：还没定是不是短的一声，或者因为短的一声重播过了。
    stopped: Option<Stopped>,
    /// 发出去的最后一个轮的编号。
    rounds: u64,
    previous: Previous,
    /// 排在最前面的那一句在等的间隔（随机取过的数留着，同一个情况不重取）。
    wait: Option<Wait>,
    pending: Pending,
    /// 最近一次「人对 AI 说话」或者「AI 对说话的人说话」的时间：聊得正热看它。
    hot_mark: Option<u64>,
    /// 「让它停」以后，到这个时间以前不开始普通的文字单位、不确定、安静了很久。
    hush_until: Option<u64>,
    /// 最近一条文字来的时间。
    last_text: Option<u64>,
    /// 不确定、安静了很久的最短间隔各翻了几倍（「它选择不说」）。普通的文字从施工 LV-36 起不翻倍，说了话也不恢复这两种
    /// （施工 LV-73）。
    doubled: [u32; 2],
    /// 不确定、安静了很久上一轮结束的时间。
    kind_end: [Option<u64>; 2],
    /// 不确定的上一轮开始的时间（两次之间的间隔从这里算）。
    unsure_start: Option<u64>,
    /// 自己开口的两种轮关着（施工 LV-55，[`Event::Proactive`]）。
    reserved: bool,
    /// 最近一次换会话的时刻（施工 LV-11）：「当前情况」里的安静时长不早于它。
    switched_at: Option<u64>,
    /// 最近一次换会话以前发出去的最后一个轮的编号：编号不大于它的轮是旧的，迟到的事件只记一笔。
    switched: u64,
    /// 换会话时停掉的、排着的句子的编号：迟到的播放事件只记一笔。
    old_ids: VecDeque<u64>,
    /// 最近一次换会话时给的「普通的文字要离 AI 上次说完多久」（施工 LV-17）；`None` 用配置里的。
    plain_after: Option<u64>,
    /// 最近一次换会话时给的「一轮最多说多久」（施工 LV-23）；`None`、0 没有闸。
    speak_max: Option<u64>,
}

/// 正在说的人声（一个人声区间，开口到结束）。时刻都是人声真实的（施工 LV-6）。
#[derive(Debug, Clone, Copy)]
struct Voice {
    /// 开口的时刻。
    onset: u64,
    /// 停下以前的那几截一共攒了多少毫秒的人声。
    heard: u64,
    /// 眼下这一截从什么时刻开始；停着的时候是 `None`。
    since: Option<u64>,
    /// 这个区间里收到的最晚的时刻：之后的停顿、接着说、结束不早于它。
    last: u64,
    /// 攒够 `cut_after` 的时候看过要不要停没有。
    decided: bool,
    /// 8 秒的时候看过准备好的句子要不要过期没有。
    held: bool,
}

impl Voice {
    /// 到 `now` 为止攒了多少毫秒的人声。
    fn heard(&self, now: u64) -> u64 {
        self.heard
            .saturating_add(self.since.map_or(0, |since| now.saturating_sub(since)))
    }
}

/// 正在播的那一句。
#[derive(Debug, Clone)]
struct Playing {
    id: u64,
    round: u64,
    duration: u64,
    /// 交出「播这一句」的时间。
    emitted: u64,
    /// 播放报「开始播了」的时间。
    started: Option<u64>,
    /// 这一轮在这一句以前一共说了多久。
    spoken_before: u64,
    /// 这一轮是不是在回应说话的人（聊得正热看它）。
    to_person: bool,
    /// 这一轮已经被打断了，这一句剩下不到 500 毫秒，让它播完。
    finishing: bool,
    text: String,
}

#[derive(Debug, Clone, Copy)]
struct AiEnd {
    at: u64,
    round: u64,
    spoken: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Wait {
    round: u64,
    row: Row,
    from: Option<u64>,
    target: u64,
}

/// 场控里留着的东西各有多少（量上限用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Held {
    /// 等着请宿主写的文字（施工 LV-70）。
    pub waiting: usize,
    /// 队里的付费单位（好没好都算，施工 LV-36）。
    pub paid: usize,
    /// 队里的点名和普通单位（好没好都算，施工 LV-36）。
    pub texts: usize,
    /// 队里的主人的单位（好没好都算，施工 LV-43）。
    pub owners: usize,
    /// 被人声打断、留着的轮（施工 LV-47）。
    pub parked: usize,
    /// 等这一轮播完再开始的「人对 AI 说的话」。
    pub addressed: usize,
    /// 要补上名字的付费文字。
    pub owed: usize,
    /// 被打断以后要开的一轮（施工 LV-76）。
    pub cutoff: usize,
    /// 这一轮排着的句子。
    pub queued: usize,
    /// 这一轮记着的完整播完的句子。
    pub done: usize,
    /// 这一轮回的行。
    pub lines: usize,
    /// 这一轮播出去的文字（字数）。
    pub text: usize,
    /// 最近播完、停掉的句子编号。
    pub recent: usize,
}

impl Floor {
    /// 照 `config` 建，随机数的种子是 `seed`。
    #[must_use]
    pub fn new(config: FloorConfig, seed: u64) -> Floor {
        Floor {
            config,
            rng: Rng::new(seed),
            now: 0,
            born: None,
            mode: Mode::default(),
            voice: None,
            voice_end: None,
            judged_to: 0,
            ducked: false,
            playing: None,
            ai_end: None,
            recent: VecDeque::new(),
            round: None,
            parked: Vec::new(),
            gate: None,
            heard: VecDeque::new(),
            resumed: None,
            stopped: None,
            rounds: 0,
            previous: Previous::Nothing,
            wait: None,
            pending: Pending::default(),
            hot_mark: None,
            hush_until: None,
            last_text: None,
            doubled: [0; 2],
            kind_end: [None; 2],
            unsure_start: None,
            reserved: false,
            switched_at: None,
            switched: 0,
            old_ids: VecDeque::new(),
            plain_after: None,
            speak_max: None,
        }
    }

    /// 配置。
    #[must_use]
    pub fn config(&self) -> &FloorConfig {
        &self.config
    }

    /// 交一个事件，拿回这一刻要做的动作。`now` 是现在的毫秒数，起点由调用者定；比上一次还早的按上一次算（记一笔）。
    /// 到了时候还没处理的事（调用者晚叫了）先按 `now` 处理，再处理这个事件。
    pub fn handle(&mut self, now: u64, event: Event) -> Vec<Action> {
        let mut out = Vec::new();
        let now = self.clock(now, &mut out);
        self.pump(now, &mut out);
        self.apply(now, event, &mut out);
        self.pump(now, &mut out);
        out
    }

    /// 下一次需要被叫醒的毫秒数；没有要等的是 `None`。总是晚于最近一次 `handle` 的时间。
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        [
            self.play_due(),
            self.voice_due(),
            self.round_due(),
            self.expire_due(),
            self.release_due(),
            self.begin_due(),
            self.gate_due(),
            self.expire_parked_due(),
            self.hold_due(),
            self.expire_cutoff_due(),
            self.expire_waiting_due(),
            self.ask_due(),
        ]
        .into_iter()
        .flatten()
        .filter(|at| *at > self.now)
        .min()
    }

    /// 现在是五个状态里的哪一个。正在播（包括被打断以后让它播完的那一句）是「AI 在说」；其次有人声是「人在说」。
    #[must_use]
    pub fn state(&self) -> State {
        if self.playing.is_some() {
            return State::Speaking;
        }
        if self.voice.is_some() {
            return State::Human;
        }
        match &self.round {
            None => State::Quiet,
            Some(round) if round.working => State::Working,
            Some(round) if round.played == 0 => State::Preparing,
            Some(_) => State::Speaking,
        }
    }

    /// 留着的东西各有多少。
    #[must_use]
    pub fn held(&self) -> Held {
        let mut held = self.pending.held();
        if let Some(round) = &self.round {
            held.queued = round.queue.len();
            held.done = round.done.len();
            held.lines = round.lines.len();
            held.text = round.text.chars().count();
        }
        held.recent = self.recent.len();
        held.parked = self.parked.len();
        held
    }

    /// 还有没说完的（施工 LV-47：口头让它停只在这时认）：正在播、有正在跑的一轮、有留着的轮、队里有单位、欠着补谢，有等着请
    /// 宿主写的文字（施工 LV-70），或者被打断以后要再开一轮（施工 LV-76）。
    #[must_use]
    pub fn unspoken(&self) -> bool {
        let pending = &self.pending;
        self.playing.is_some()
            || self.round.is_some()
            || !self.parked.is_empty()
            || !pending.paid.is_empty()
            || !pending.texts.is_empty()
            || !pending.owners.is_empty()
            || !pending.owed.is_empty()
            || !pending.waiting.is_empty()
            || pending.cutoff.is_some()
    }

    /// 时间往前走；往回走的按上一次算。
    fn clock(&mut self, now: u64, out: &mut Vec<Action>) -> u64 {
        if self.born.is_none() {
            self.born = Some(now);
        }
        if now < self.now {
            note(out, What::Ignore, Why::Odd(Odd::ClockBack), self.now - now);
            return self.now;
        }
        self.now = now;
        now
    }

    fn apply(&mut self, now: u64, event: Event, out: &mut Vec<Action>) {
        match event {
            Event::Onset { at } => self.onset(now, at.min(now), out),
            Event::Pause { at } => self.pause(at.min(now), out),
            Event::Resume { at } => self.resume(at.min(now), out),
            Event::Quiet { at } => self.quiet(at.min(now), out),
            Event::Judged(judged) => self.judged(now, &judged, out),
            Event::Written(written) => self.written(now, written, out),
            Event::Follow { id, kind } => self.follow(&id, kind, out),
            Event::Ready { id } => self.ready_unit(now, &id, out),
            Event::Withdraw { id } => self.withdraw(&id, out),
            Event::Mode(mode) => self.mode = mode,
            Event::RoundStarted { round } => self.round_started(now, round, out),
            Event::Sentence(sentence) => self.sentence(now, &sentence, out),
            Event::ToolStarted { round } => self.tool(now, round, true, out),
            Event::ToolReturned { round } => self.tool(now, round, false, out),
            Event::RoundEnded { round } => self.round_ended(now, round, out),
            Event::PlayStarted { id } => self.play_started(now, id, out),
            Event::PlayEnded { id } => self.play_ended(now, id, false, out),
            Event::PlayStopped { id, .. } => self.play_ended(now, id, true, out),
            Event::Address { on } => self.address(now, on, out),
            Event::Hush => self.hush(now, out),
            Event::Switch {
                plain_after,
                speak_max,
            } => self.switch(now, plain_after, speak_max, out),
            Event::Direct { round } => self.direct(round, out),
            Event::Cancel { round } => self.cancel(now, round, out),
            Event::Revise { round, keep } => self.revise(now, round, keep, out),
            Event::Took { round, how } => self.took(now, round, how, out),
            Event::Proactive { on } => self.reserved = !on,
            Event::Tick => {}
        }
    }

    /// 到了时候的事按先后推下去，直到没有变化：播放超时、人声攒够 `cut_after` 和开口 8 秒、一轮超时、句子过期、一轮说够了
    /// （施工 LV-23）、留着的轮写完了就收尾（施工 LV-47）或者留得太久作废、等着的普通的文字等太久不回了（施工 LV-70）、一轮
    /// 收尾、播下一句、开始下一轮（或者接着说留着的）、没有别的能开就请宿主写下一条（施工 LV-70）。
    fn pump(&mut self, now: u64, out: &mut Vec<Action>) {
        for _ in 0..PUMP_MAX {
            let changed = self.watch_play(now, out)
                || self.watch_voice(now, out)
                || self.watch_round(now, out)
                || self.expire(now, out)
                || self.cap(now, out)
                || self.settle_parked(now, out)
                || self.expire_parked(now, out)
                || self.hold_lost(now, out)
                || self.expire_cutoff(now, out)
                || self.expire_waiting(now, out)
                || self.finish(now, out)
                || self.release(now, out)
                || self.begin(now, out)
                || self.ask(now, out);
            if !changed {
                break;
            }
        }
    }

    /// 聊得正热到什么时候为止。
    fn hot_end(&self) -> u64 {
        self.hot_mark
            .map_or(0, |mark| mark.saturating_add(self.config.hot))
    }
}

/// 记一笔。
fn note(out: &mut Vec<Action>, what: What, why: Why, waited: u64) {
    out.push(Action::Log(Note { what, why, waited }));
}

/// 按字符截。
fn clip(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

/// 往有上限的队列里放：满了丢最早的，交回丢了没有。
fn push_capped<T>(queue: &mut VecDeque<T>, item: T, limit: usize) -> bool {
    let mut dropped = false;
    while queue.len() >= limit.max(1) {
        queue.pop_front();
        dropped = true;
    }
    queue.push_back(item);
    dropped
}
