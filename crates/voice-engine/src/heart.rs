//! 心脏：同步的、不看钟的那一层。收消息，换成「什么时候说」（`voice_turn::Turn`）的事件，把它要做的几件变成对头脑、嘴、记录的
//! 调用；要花时间的事交回成 [`Job`]。
//!
//! 听这一头在 `listen.rs`：人声、片段排队认字，照片段的先后（不照认完的先后）交出去。说这一头在 `speak.rs`：头脑的字切句、去旁白、
//! 过「念得出来」、排队合成，合成好的照先后报「写好了一句」；这一轮的结束排在它写的句子后面报。播的那一头在 `play.rs`：念、停（先
//! 问嘴播到哪里再停）、记念到了哪里和没念的几句。
//!
//! 晚到的结果（认完的字、合成好的句子、头脑的字、嘴报的播完）都对照现在的状态认一遍：不是手上那一轮的、不是正在播的那一次的，记
//! 一笔丢掉，不会让作废了的那一轮又出声。

mod listen;
mod play;
mod speak;

#[cfg(test)]
mod tests;

use std::collections::{BTreeSet, VecDeque};
use std::sync::Arc;

use voice_turn::{Action, Event, State, Step, Turn};

use crate::{
    Banned, Brain, Clip, EngineConfig, Entry, Heard, Log, Lost, Mouth, Msg, RoundState, Speakable,
};

/// 心脏交回的、要外面的线程去做的事。
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// 认这一段（做完交回 [`Msg::Transcribed`]，带着同一个编号）。
    Recognize {
        /// 片段的编号。
        piece: u64,
        /// 声音。
        audio: Vec<f32>,
    },
    /// 合成这一句（做完交回 [`Msg::Synthesized`]）。同一轮的照先后合成。
    Synthesize {
        /// 哪一轮。
        round: u64,
        /// 哪一句。
        id: u64,
        /// 念的文字。
        text: String,
    },
    /// 这一轮排着还没合成的都不合成了（作废了，或者合成连着失败到了上限）。
    Forget {
        /// 哪一轮。
        round: u64,
    },
    /// 播这一段（开始播、播完、被停、出错都作为 [`Msg::Mouth`] 交回）。
    Play {
        /// 哪一次播放：同一句再播一遍是另一个编号，前一遍晚到的结果认得出来。
        id: u64,
        /// 声音。
        clip: Clip,
        /// 交出这一件时心脏一共叫过几次「停下」：嘴的线程开始播以前，「停下」的次数已经变了的，这一件是停下以前排的，
        /// 不播。
        stops: u64,
    },
}

/// 心脏里留着的东西各有多少（量上限用）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeartHeld {
    /// 等认字的片段。
    pub pieces: usize,
    /// 「说」的流水线上的句子和事件。
    pub speech: usize,
    /// 切句时攒着的字。
    pub split: usize,
    /// 记着的合成好了的句子。
    pub given: usize,
    /// 其中还留着声音的。
    pub clips: usize,
    /// 还没有结局的弹幕。
    pub chats: usize,
}

/// 手上的一轮，和它怎么了：字幕用。
struct Hand {
    round: u64,
    /// 开它的时候一起交的几条。
    items: Vec<u64>,
    state: RoundState,
}

/// 心脏。
pub struct Heart {
    config: EngineConfig,
    turn: Turn,
    brain: Box<dyn Brain + Send>,
    mouth: Arc<dyn Mouth + Send + Sync>,
    log: Box<dyn Log + Send>,
    speakable: Speakable,
    /// 见过的最晚的时间。
    now: u64,
    jobs: Vec<Job>,
    /// 还要交给 `turn` 的事件，照先后。
    later: VecDeque<Event>,
    hand: Option<Hand>,
    // 听这一头。
    /// 编过几段人声。
    voices: u64,
    talk: Option<listen::Talk>,
    /// 完了、还没认完的人声区间：最后一个片段、那段人声的编号。
    ending: VecDeque<(u64, u64)>,
    /// 人声最长连续了多久。
    longest: u64,
    /// 什么时候按了「对它说」，按了以后还没有人说话。
    pressed: Option<u64>,
    next_piece: u64,
    pieces: VecDeque<listen::Waiting>,
    /// 还没有结局的付费的：编号，和它的名字，读音在前。
    owed: Vec<(u64, Vec<(String, String)>)>,
    /// 还没有结局的弹幕：编号，和它说的事（`sound::topics`）。
    chats: Vec<(u64, BTreeSet<String>)>,
    // 说这一头。
    /// 手上那一轮的流水线；后面可能还有外面开的一轮，等前面写好的合成完。
    speeches: Vec<speak::Speech>,
    next_sentence: u64,
    given: VecDeque<play::Given>,
    /// 还没告诉头脑的：没念的几句，和念到了哪里。
    unsaid: Vec<play::Unsaid>,
    reached: Option<(u64, Heard)>,
    /// 回它们的写好了几句、还没合成好，那一轮就被打断的几条：`voice-turn` 没收到过「写好了」。
    drafted: Vec<u64>,
    playing: Option<play::Playing>,
    /// 交给嘴播过几次。
    plays: u64,
    /// 一共叫过几次「停下」。
    stops: u64,
    /// 记过「开始播了」（[`Entry::Saying`]）、还没记「播完了」的那一句：轮、编号。
    announced: Option<(u64, u64)>,
    /// 念之前的禁词（施工 LV-14）。
    banned: Banned,
    /// 一条回答只念头一段（施工 LV-81）。
    brief: bool,
}

impl Heart {
    /// 建一个心脏。`mouth` 在这里只用来停下、问播到哪里（播由嘴的线程做）。
    #[must_use]
    pub fn new(
        config: EngineConfig,
        brain: Box<dyn Brain + Send>,
        mouth: Arc<dyn Mouth + Send + Sync>,
        log: Box<dyn Log + Send>,
        speakable: Speakable,
    ) -> Heart {
        Heart {
            config,
            turn: Turn::default(),
            brain,
            mouth,
            log,
            speakable,
            now: 0,
            jobs: Vec::new(),
            later: VecDeque::new(),
            hand: None,
            voices: 0,
            talk: None,
            ending: VecDeque::new(),
            longest: 0,
            pressed: None,
            next_piece: 0,
            pieces: VecDeque::new(),
            owed: Vec::new(),
            chats: Vec::new(),
            drafted: Vec::new(),
            speeches: Vec::new(),
            next_sentence: 0,
            given: VecDeque::new(),
            unsaid: Vec::new(),
            reached: None,
            playing: None,
            plays: 0,
            stops: 0,
            announced: None,
            banned: Banned::default(),
            brief: false,
        }
    }

    /// 交一条消息，交回要外面去做的事。`now` 是现在的毫秒数；比上一次还早的按上一次算。
    pub fn step(&mut self, now: u64, msg: Msg) -> Vec<Job> {
        self.now = self.now.max(now);
        self.mouth_late();
        match msg {
            Msg::Onset { at } => self.onset(at),
            Msg::Pause { .. } => self.pause(),
            Msg::Resume { .. } => self.resume(),
            Msg::Quiet { at } => self.quiet(at),
            Msg::Piece(piece) => self.piece(piece),
            Msg::Transcribed { piece, result } => self.transcribed(piece, result),
            Msg::Brain(thought) => self.thought(thought),
            Msg::Synthesized { round, id, result } => self.synthesized(round, id, result),
            Msg::Mouth(spoken) => self.spoken(spoken),
            Msg::Control(control) => self.control(control),
            Msg::Written(written) => self.written(written),
            Msg::Voice { round, text, clip } => self.voiced(round, text, clip),
            Msg::Brief(on) => self.brief = on,
            Msg::Patience(patience) => self.turn.patience(patience),
            Msg::Banned(words) => {
                self.banned = Banned::new(&words);
                self.log.record(&Entry::Banned {
                    words: self.banned.len(),
                });
            }
            Msg::Tick => self.later.push_back(Event::Tick),
        }
        self.pump();
        std::mem::take(&mut self.jobs)
    }

    /// 下一次该叫它的毫秒数（到点交 [`Msg::Tick`]）；没有要等的是 `None`。
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        let late = self.playing.as_ref().map(|playing| playing.late);
        self.turn.deadline().into_iter().chain(late).min()
    }

    /// 现在在做什么。
    #[must_use]
    pub fn state(&self) -> State {
        self.turn.state()
    }

    /// 外面有上限的队列满了、丢了 `count` 件：记一笔。
    pub fn lost(&mut self, what: Lost, count: usize) {
        if count > 0 {
            self.log.record(&Entry::Lost { what, count });
        }
    }

    /// 留着的东西各有多少。
    #[must_use]
    pub fn held(&self) -> HeartHeld {
        HeartHeld {
            pieces: self.pieces.len(),
            speech: self.speeches.iter().map(speak::Speech::waiting).sum(),
            split: self.speeches.iter().map(speak::Speech::split).sum(),
            given: self.given.len(),
            clips: self.given.iter().filter(|one| one.clip.is_some()).count(),
            chats: self.chats.len(),
        }
    }

    /// 交一个事件，做完它带来的事。
    fn feed(&mut self, event: Event) {
        self.later.push_back(event);
        self.pump();
    }

    /// 排着的事件照先后交，做它们交回的几件；都交完了，流水线上能报的再报一件，直到没有。
    fn pump(&mut self) {
        loop {
            while let Some(event) = self.later.pop_front() {
                self.turn_on(event);
            }
            self.sweep();
            if !self.release() {
                return;
            }
        }
    }

    fn turn_on(&mut self, event: Event) {
        let actions = self.turn.handle(self.now, event.clone());
        // 外面开的一轮，安静期里来的不要，当场就打断它。
        let foreign = match event {
            Event::Foreign { round, .. } => Some(round),
            _ => None,
        };
        let taken = foreign.filter(|round| !actions.contains(&Action::Interrupt { round: *round }));
        if event != Event::Tick || !actions.is_empty() {
            let actions = actions.clone();
            self.log.record(&Entry::Turn { event, actions });
        }
        for action in actions {
            self.act(action);
        }
        if let Some(round) = taken {
            self.take_up(round, &[]);
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Open {
                round,
                items,
                owner,
                names,
                unheard,
            } => self.open(round, &items, owner, &names, &unheard),
            Action::Interrupt { round } => {
                self.mark(round, RoundState::Interrupted);
                let before = self.unsaid.len();
                self.abandon(round);
                let read = self.given.iter().any(|one| one.is_read(round));
                if self.unsaid.len() > before && !read {
                    let hand = self.hand.iter().filter(|hand| hand.round == round);
                    self.drafted.extend(hand.flat_map(|hand| &hand.items));
                }
                self.brain.interrupt(round);
            }
            Action::Join { round, id } => {
                if !self.brain.join(round, id) {
                    let step = Step::Joined { id, joined: false };
                    self.later.push_back(Event::Round { round, step });
                }
            }
            Action::Say { round, line } => self.say(round, line),
            Action::Hush => self.hush(),
            Action::Cut {
                round,
                line,
                stopped,
            } => self.cut(round, line, stopped),
            Action::Settle { id, outcome } => {
                self.owed.retain(|(of, _)| *of != id);
                self.chats.retain(|(of, _)| *of != id);
                self.brain.settle(id, outcome);
            }
        }
    }

    // ---- 手上的一轮 ----

    /// 开一轮：上一轮没念的先告诉头脑。
    fn open(&mut self, round: u64, items: &[u64], owner: bool, sounds: &[String], unheard: &[u64]) {
        self.take_up(round, items);
        self.tell();
        self.given.clear();
        self.speeches
            .insert(0, speak::Speech::new(round, self.brief));
        // 要补的名字交回来的是读音，换回原来的写法。
        let names = |sound: &String| {
            let mut of = self.owed.iter().filter(|(id, _)| items.contains(id));
            of.find_map(|(_, names)| names.iter().find(|(one, _)| one == sound))
        };
        let names = sounds.iter().filter_map(names);
        let names: Vec<String> = names.map(|(_, name)| name.clone()).collect();
        let drafted = std::mem::take(&mut self.drafted);
        let texts = self.chats.iter().map(|(id, _)| id);
        let texts: Vec<&u64> = texts.chain(self.owed.iter().map(|(id, _)| id)).collect();
        let is_unheard =
            |id: &&u64| unheard.contains(id) || drafted.contains(id) && texts.contains(id);
        let unheard: Vec<u64> = items.iter().filter(is_unheard).copied().collect();
        if !self.brain.open(round, items, owner, &names, &unheard) {
            let step = Step::Failed;
            self.later.push_back(Event::Round { round, step });
        }
    }

    /// 手上换成了 `round`，要回的是 `items`。
    fn take_up(&mut self, round: u64, items: &[u64]) {
        self.put_down();
        let state = RoundState::Started;
        self.log.record(&Entry::Round { round, state });
        let state = RoundState::Ended;
        let items = items.to_vec();
        self.hand = Some(Hand {
            round,
            items,
            state,
        });
    }

    /// 手上的放下了：都念完了，或者作废了。
    fn put_down(&mut self) {
        self.drop_unread();
        if let Some(Hand { round, state, .. }) = self.hand.take() {
            self.abandon(round);
            self.log.record(&Entry::Round { round, state });
        }
    }

    /// 手上的是这一轮的话，它怎么了；已经没有好好结束的不改。
    fn mark(&mut self, round: u64, state: RoundState) {
        let its = |hand: &&mut Hand| hand.round == round && hand.state != RoundState::Interrupted;
        if let Some(hand) = self.hand.as_mut().filter(its) {
            hand.state = state;
        }
    }

    /// 每件事做完以后收拾：作废了的不留，手上没有了的放下，没念的告诉头脑。
    fn sweep(&mut self) {
        self.held_back();
        if self.drop_unread() {
            self.scrap();
        }
        if self.turn.state() == State::Listen {
            self.put_down();
            self.given.clear();
        }
        if self.hand.is_none() || self.reached.is_some() {
            self.tell();
        }
    }
}

/// 往有上限的队列里放：满了丢最早的，交回丢了几件。
fn push_capped<T>(queue: &mut VecDeque<T>, item: T, limit: usize) -> usize {
    let mut dropped = 0;
    while queue.len() >= limit.max(1) {
        queue.pop_front();
        dropped += 1;
    }
    queue.push_back(item);
    dropped
}
