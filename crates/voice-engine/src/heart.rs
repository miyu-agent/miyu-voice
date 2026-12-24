//! 心脏：同步的、不看钟的那一层。收消息，管「对谁说」和场控，把场控的动作变成对头脑、嘴、记录的调用；要花时间的事交回
//! 成 [`Job`]。
//!
//! 听这一头在 `listen.rs`：片段排队认字，照片段的先后（不照认完的先后）交给「对谁说」、头脑、场控。说这一头在 `speak.rs`：
//! 头脑的字切句、过「念得出来」、排队合成，合成好的照先后交给场控；头脑的别的事件（开始用工具、结束）排在同一条流水线上，
//! 前面的句子合成完以前不越过它们。播的那一头在 `play.rs`：播、停（先问嘴播到哪里再停）、打断时算「听到了哪里」。
//! 一轮说够了（施工 LV-23，场控交 `Capped`）在 `capped.rs` 收住（施工 LV-19 光调工具的闸施工 LV-43 拿掉了，宿主管）。
//! 切出来的句子先去掉括号里的旁白（施工 LV-21），
//! 去完没有要念的字的整句不交出去，一轮全是这样的和交回空回答一样，是「它选择不说」。
//!
//! 晚到的结果（认完的字、合成好的句子、头脑的字、嘴报的播完）都对照现在的状态认一遍：不属于正在说的那一轮、不是正在播的
//! 那一句的，记一笔丢掉，不会让被打断的那一轮又出声。

mod capped;
mod listen;
mod play;
mod speak;

#[cfg(test)]
mod tests;

use std::collections::VecDeque;
use std::sync::Arc;

use voice_floor::{Action, Event, Floor, Held, Mode, What, Whom};

use crate::{
    Banned, Brain, Clip, EngineConfig, Entry, Log, Lost, Mouth, Msg, RoundState, Speakable,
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
    /// 这一轮排着还没合成的都不合成了（这一轮被打断了，或者合成连着失败到了上限）。
    Forget {
        /// 哪一轮。
        round: u64,
    },
    /// 播这一段（开始播、播完、被停、出错都作为 [`Msg::Mouth`] 交回）。
    Play {
        /// 哪一句。
        id: u64,
        /// 声音。
        clip: Clip,
        /// 交出这一件时心脏一共叫过几次「停下」：嘴的线程开始播以前，「停下」的次数已经变了的，这一件是停下以前排的，
        /// 不播。
        stops: u64,
    },
    /// 让听的那一头就地结束这一句（「对它说」在人说话中途被关掉）。
    EndUtterance,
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
    /// 记着的交给场控的句子。
    pub given: usize,
    /// 其中还留着声音的。
    pub clips: usize,
    /// 记着的台本的行。
    pub lines: usize,
    /// 最近停下的句子。
    pub stopped: usize,
    /// 场控里留着的。
    pub floor: Held,
    /// 「对谁说」留着的文字、说过的话。
    pub whom: (usize, usize),
}

/// 心脏。
pub struct Heart {
    config: EngineConfig,
    floor: Floor,
    whom: Whom,
    brain: Box<dyn Brain + Send>,
    mouth: Arc<dyn Mouth + Send + Sync>,
    log: Box<dyn Log + Send>,
    speakable: Speakable,
    /// 见过的最晚的时间。
    now: u64,
    jobs: Vec<Job>,
    /// 还要交给场控的事件（处理场控的动作时生出来的），照先后。
    later: VecDeque<Event>,
    /// 正在把 `later` 交给场控：这时生出来的事件排在后面，不嵌套着交。
    pumping: bool,
    /// 交给场控的主动还是保守。
    mode: Mode,
    // 听这一头。
    next_piece: u64,
    pieces: VecDeque<listen::Waiting>,
    /// 台本的行的编号和说话人。
    lines: VecDeque<(String, String)>,
    // 说这一头。一轮一条流水线：正在跑的那一轮，加上场控留着的轮（施工 LV-47）各一条。
    speeches: Vec<speak::Speech>,
    /// 头脑叫停的轮（施工 LV-51 `Thought::Stopped`）、还没播就收回的轮（施工 LV-70）：场控交回打断时告诉头脑「收住」。
    stopping: VecDeque<u64>,
    /// 停下但留着的句子（施工 LV-47 `Hold`）：被停的那次播放晚到的「播完了、停了」认出来丢掉，不当成重播的那次。
    ghosts: VecDeque<u64>,
    next_sentence: u64,
    given: VecDeque<play::Given>,
    /// 交出了「播这一句」、还没播完的那一句。
    playing: Option<u64>,
    /// 一共叫过几次「停下」。
    stops: u64,
    /// 最近停下的句子。
    stopped: VecDeque<u64>,
    /// 最近一次停下的是哪一句、嘴说它播了多少毫秒（打断时算「听到了哪里」用）。
    cut_at: Option<(u64, Option<u64>)>,
    /// 记过「开始播了」（[`Entry::Saying`]）、还没记「播完了」的那一句。
    announced: Option<u64>,
    /// 念之前的禁词（施工 LV-14）。
    banned: Banned,
    /// 一条回答只念头一段（施工 LV-81）。
    brief: bool,
    /// 被禁词拿掉、场控已经「停下」了的句子：轮、编号、原文。这一轮结束或者被打断时和别的没说出来的合成一条告诉头脑。
    withheld: VecDeque<(u64, u64, String)>,
    /// 场控说说够了的那一轮和它说了多少毫秒（施工 LV-23）：紧接着的「打断这一轮」叫头脑收住，记 [`Entry::Capped`]。
    capped: Option<(u64, u64)>,
}

impl Heart {
    /// 建一个心脏。`mouth` 在这里只用来调音量、停下、问播到哪里（播由嘴的线程做）。
    #[must_use]
    pub fn new(
        config: EngineConfig,
        brain: Box<dyn Brain + Send>,
        mouth: Arc<dyn Mouth + Send + Sync>,
        log: Box<dyn Log + Send>,
        speakable: Speakable,
    ) -> Heart {
        Heart {
            floor: Floor::new(config.floor.clone(), config.seed),
            whom: Whom::new(config.whom.clone()),
            config,
            brain,
            mouth,
            log,
            speakable,
            now: 0,
            jobs: Vec::new(),
            later: VecDeque::new(),
            pumping: false,
            mode: Mode::default(),
            next_piece: 0,
            pieces: VecDeque::new(),
            lines: VecDeque::new(),
            speeches: Vec::new(),
            ghosts: VecDeque::new(),
            stopping: VecDeque::new(),
            next_sentence: 0,
            given: VecDeque::new(),
            playing: None,
            stops: 0,
            stopped: VecDeque::new(),
            cut_at: None,
            announced: None,
            banned: Banned::default(),
            brief: false,
            withheld: VecDeque::new(),
            capped: None,
        }
    }

    /// 交一条消息，交回要外面去做的事。`now` 是现在的毫秒数；比上一次还早的按上一次算。
    pub fn step(&mut self, now: u64, msg: Msg) -> Vec<Job> {
        self.now = self.now.max(now);
        // 听的事件带人声真实的时刻（采样换算的，可能比现在略晚）：照原样交给场控，场控把晚于现在的当成现在（和这里交给它的
        // 现在是同一个钟）。
        match msg {
            Msg::Onset { at } => self.feed_floor(Event::Onset { at }),
            Msg::Pause { at } => self.feed_floor(Event::Pause { at }),
            Msg::Resume { at } => self.feed_floor(Event::Resume { at }),
            Msg::Quiet { at } => self.feed_floor(Event::Quiet { at }),
            Msg::Piece(piece) => self.piece(piece),
            Msg::Transcribed { piece, result } => self.transcribed(piece, result),
            Msg::Brain(thought) => self.thought(thought),
            Msg::Synthesized { round, id, result } => self.synthesized(round, id, result),
            Msg::Mouth(spoken) => self.spoken(spoken),
            Msg::Control(control) => self.control(control),
            Msg::Written(written) => self.written(written),
            Msg::Ready { id } => self.feed_floor(Event::Ready { id }),
            Msg::Withdraw { id } => self.feed_floor(Event::Withdraw { id }),
            Msg::Follow { id, kind } => self.feed_floor(Event::Follow { id, kind }),
            Msg::Voice { round, text, clip } => self.voiced(round, text, clip),
            Msg::Brief(on) => self.brief = on,
            Msg::Banned(words) => {
                self.banned = Banned::new(&words);
                self.log.record(&Entry::Banned {
                    words: self.banned.len(),
                });
            }
            Msg::Tick => self.feed_floor(Event::Tick),
        }
        self.watch_mode();
        std::mem::take(&mut self.jobs)
    }

    /// 下一次该叫它的毫秒数（到点交 [`Msg::Tick`]）；没有要等的是 `None`。
    #[must_use]
    pub fn deadline(&self) -> Option<u64> {
        self.floor.deadline()
    }

    /// 场控现在是五个状态里的哪一个。
    #[must_use]
    pub fn state(&self) -> voice_floor::State {
        self.floor.state()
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
            speech: self
                .speeches
                .iter()
                .map(|speech| speech.items.len())
                .max()
                .unwrap_or(0),
            split: self
                .speeches
                .iter()
                .map(|speech| speech.splitter.held())
                .max()
                .unwrap_or(0),
            given: self.given.len(),
            clips: self
                .given
                .iter()
                .filter(|given| given.clip.is_some())
                .count(),
            lines: self.lines.len(),
            stopped: self.stopped.len(),
            floor: self.floor.held(),
            whom: (self.whom.held_posts(), self.whom.held_turns()),
        }
    }

    /// 交一个事件给场控，照先后做它交回的动作；做动作时又生出来的事件排在后面接着交。
    fn feed_floor(&mut self, event: Event) {
        self.later.push_back(event);
        if self.pumping {
            return;
        }
        self.pumping = true;
        while let Some(event) = self.later.pop_front() {
            for action in self.floor.handle(self.now, event) {
                self.act(action);
            }
        }
        self.pumping = false;
    }

    /// 做场控的一个动作。
    fn act(&mut self, action: Action) {
        match action {
            Action::Start(start) => self.started(&start),
            Action::Merge { round, line, quiet } => self.brain.merge(round, &[line], quiet),
            Action::Drop { round } => {
                push_capped(&mut self.stopping, round, crate::STOPPED_MAX);
            }
            Action::Play { id } => self.play(id),
            Action::Duck => self.mouth.set_volume(self.config.duck.clamp(0.0, 1.0)),
            Action::Unduck => self.mouth.set_volume(1.0),
            Action::Stop => self.stop(),
            Action::Hold { id } => self.hold(id),
            Action::Park { round } => self.park(round, true),
            Action::Resume { round } => self.park(round, false),
            Action::Interrupt { round, reached } => self.interrupted(round, &reached),
            Action::Unsaid { ids } => self.unsaid_ids(&ids),
            Action::EndUtterance => self.jobs.push(Job::EndUtterance),
            Action::Capped { round, spoken } => self.capped = Some((round, spoken)),
            Action::Invite { ids } => self.brain.invite(&ids),
            Action::Recall { id, round } => {
                self.brain.recall(&id);
                if let Some(round) = round {
                    // 紧接着的「打断这一轮」是收回（施工 LV-70）：没播过，不报听到了哪里。
                    push_capped(&mut self.stopping, round, crate::STOPPED_MAX);
                }
            }
            Action::Late { ids } => self.brain.late(&ids),
            Action::Log(note) => {
                self.log.record(&Entry::Floor(note));
                self.round_entry(note.what);
            }
        }
    }

    /// 场控记的开始、打断、结束一轮，另记成 [`Entry::Round`]（施工 LV-9：字幕用）。正常结束的看这一轮交没交给场控过句子：
    /// 没交过的是「它选择不说」。
    fn round_entry(&mut self, what: What) {
        let (round, state) = match what {
            What::Start(round) => (round, RoundState::Started),
            What::Interrupt(round) => (round, RoundState::Interrupted),
            What::Finish(round) => {
                // 这一轮正常到头了：被禁词拿掉的那几句告诉头脑没说出来（施工 LV-14）。
                self.unsaid_merged(round, Vec::new());
                let given = self
                    .speeches
                    .iter()
                    .find(|speech| speech.round == round)
                    .map_or(0, |speech| speech.given);
                let state = if given == 0 {
                    RoundState::Silent
                } else {
                    RoundState::Ended
                };
                (round, state)
            }
            _ => return,
        };
        self.log.record(&Entry::Round { round, state });
    }

    /// 主动还是保守：按「最近 5 分钟有没有第二个人声」，变了才交给场控。
    fn watch_mode(&mut self) {
        let mode = if self.whom.second_voice(self.now) {
            Mode::Cautious
        } else {
            Mode::Active
        };
        if mode != self.mode {
            self.mode = mode;
            self.feed_floor(Event::Mode(mode));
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
