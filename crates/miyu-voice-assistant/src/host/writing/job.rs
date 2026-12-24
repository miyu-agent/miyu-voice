//! 一件活和它的段（施工 LV-37）：存字、判第一句、报好、让出场、后续、绑上时照先后交、收尾、收住。

use voice_engine::{Clip, Splitter, Thought};
use voice_floor::Reason;

use super::{Class, Do, Text, Why};

mod bind;
mod close;
mod joined;
mod segment;
mod stop;

use close::speaks;
pub(super) use joined::Before;
use joined::Joined;
use segment::{Born, Segment};
pub(super) use segment::{Item, Play};

/// 一件活是从哪来的。
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Origin {
    /// 文字：场控请写的那几条（付费的、点名的一条，普通的可以有几条，施工 LV-70），或者主人自己打的一条。收回了的是空的。
    Text(Vec<Text>),
    /// 场控开的一轮。
    Floor {
        reason: Reason,
        seqs: Vec<u64>,
        direct: bool,
        round: u64,
    },
    /// 主线上不是宿主开的一轮（外来的轮）。`typed`：人发话开的（施工 LV-51：只有它算「主人」，回报、定时这类照普通的文字）。
    Foreign { typed: bool },
}

/// 一件活写到哪了。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Write {
    /// 等主线。
    Waiting,
    /// 主线轮到它了，在等一张现在的画面（施工 LV-79）：主线算忙，核心那一轮还没开。
    Looking,
    /// 开轮的请求发出去了。
    Responding,
    /// 核心那一轮在跑。
    Running,
    /// 核心那一轮结束了。
    Ended,
    /// 开不成、被收住了。
    Failed(Why),
}

/// 一件活在不在主线上（开过轮、外来的轮）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    None,
    Main,
}

/// 一件活的工具到哪了。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tools {
    /// 没有在调。
    Idle,
    /// 这一批开始了，还不知道调的是什么。
    Pending,
    /// 这一批开着，还没回来。
    Open,
}

/// 有没有一次模型请求在路上（施工 LV-83：并进来的那一句它听没听到）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Model {
    Idle,
    Asked,
}

/// 一件活。
#[derive(Debug, Clone)]
pub(super) struct Job {
    pub(super) id: u64,
    pub(super) origin: Origin,
    /// 头一段的编号；后续是它加 `+<n>`。
    base: String,
    /// 后续报给场控的那一类。
    class: Class,
    pub(super) place: Place,
    pub(super) write: Write,
    pub(super) segments: Vec<Segment>,
    /// 新的一段从它切起（场景里一条回答只念头一段，施工 LV-81）。
    splitter: Splitter,
    /// 建过几个后续。
    follows: u32,
    /// 让出场的时刻。
    pub(super) yielded: Option<u64>,
    /// 让出场以后调了几批工具。
    steps: u32,
    /// 被打断、收住了：之后的字不要了。
    pub(super) cut: bool,
    /// 最近一次和它有关的事件。
    pub(super) last_event: u64,
    /// 报好过一段。
    pub(super) reported: bool,
    /// 核心那一轮的序号（`turn.started`）。
    pub(super) turn: Option<u64>,
    /// 开轮以前要过画面了没有、要到的那张的序号（施工 LV-79）。
    pub(super) looked: bool,
    pub(super) look: Option<u64>,
    model: Model,
    /// 并进来了一句，还没有下文；一共并进来几句（施工 LV-83）。
    joined: Option<Joined>,
    joins: u32,
    /// 不要了、还没记「没说出来」的字（施工 LV-83）。
    pub(super) lost: Vec<String>,
    /// 场控开的轮：开轮时放进 `to` 的几条（施工 LV-83：核心收下以后就当过触发了）。
    pub(super) sent: Vec<u64>,
    /// 开轮失败了几次。
    pub(super) retries: u32,
    /// 开轮回应的 `events`（认只带事实的那一轮，施工 LV-43）。
    pub(super) answer: Vec<u64>,
    /// 工具：这一批开始了、调的是什么还不知道（等这一批的 `message.assistant`，施工 LV-43），或者开着还没回来。
    tools: Tools,
}

impl Job {
    pub(super) fn new(id: u64, now: u64, origin: Origin) -> Job {
        let (base, class, segments, place, write) = match &origin {
            Origin::Text(texts) => {
                let base = texts.first().map(Text::unit).unwrap_or_default();
                let class = texts.first().map_or(Class::Plain, |text| text.class);
                let first = Segment::new(base.clone(), Born::Written);
                (base, class, vec![first], Place::None, Write::Waiting)
            }
            Origin::Floor { reason, round, .. } => {
                let base = format!("R{round}");
                let mut first = Segment::new(base.clone(), Born::Opened);
                first.play = Play::Bound(*round);
                first.round = Some(*round);
                let class = match reason {
                    Reason::Addressed => Class::Owner,
                    Reason::Thanks => Class::Paid,
                    _ => Class::Named,
                };
                (base, class, vec![first], Place::None, Write::Waiting)
            }
            Origin::Foreign { typed } => (
                format!("M{id}"),
                if *typed { Class::Owner } else { Class::Plain },
                Vec::new(),
                Place::Main,
                Write::Running,
            ),
        };
        Job {
            id,
            origin,
            base,
            class,
            place,
            write,
            segments,
            splitter: Splitter::default(),
            follows: 0,
            yielded: None,
            steps: 0,
            cut: false,
            last_event: now,
            reported: false,
            turn: None,
            model: Model::Idle,
            joined: None,
            joins: 0,
            lost: Vec::new(),
            looked: false,
            look: None,
            sent: Vec::new(),
            retries: 0,
            answer: Vec::new(),
            tools: Tools::Idle,
        }
    }

    /// 场控请写的（施工 LV-70）：`unit` 是场控给这个单位的编号。
    pub(super) fn invited(id: u64, now: u64, unit: &str, texts: Vec<Text>) -> Job {
        let mut job = Job::new(id, now, Origin::Text(texts));
        job.base = unit.to_string();
        job.segments = vec![Segment::new(unit.to_string(), Born::Written)];
        job
    }

    /// 场景里的活：一条回答只念头一段。
    pub(super) fn in_scene(mut self, on: bool) -> Job {
        self.splitter = Splitter::new(on);
        for seg in &mut self.segments {
            seg.splitter = self.splitter.clone();
        }
        self
    }

    /// 是场控的单位 `unit` 的那一件（收回了的、收住了的不算）。
    pub(super) fn is_unit(&self, unit: &str) -> bool {
        matches!(self.origin, Origin::Text(_)) && !self.cut && self.base == unit
    }

    /// 主人自己打的一条文字（施工 LV-70）。
    pub(super) fn typed_text(&self) -> bool {
        self.class == Class::Owner && !self.texts().is_empty()
    }

    /// 头一段在场控里的编号。
    pub(super) fn unit(&self) -> String {
        self.base.clone()
    }

    /// 回的是哪几条文字；不是文字的活、收回了的是空的。
    pub(super) fn texts(&self) -> &[Text] {
        match &self.origin {
            Origin::Text(texts) => texts,
            Origin::Floor { .. } | Origin::Foreign { .. } => &[],
        }
    }

    /// 它的这几条文字没回成、不会再回：各推一条 `dropped`。
    pub(super) fn drop_texts(&self, why: Why, out: &mut Vec<Do>) {
        for text in self.texts() {
            out.push(Do::Dropped { seq: text.seq, why });
        }
    }

    /// 有没有占着场、场控轮到就会说的：开了轮的段，或者报好了的主人那一类的段（场控不等别的，马上就开）。有的时候请来的文字先
    /// 不写（施工 LV-70：AI 说着的时候不写别的）。
    pub(super) fn on_stage(&self) -> bool {
        self.segments.iter().any(|seg| match seg.play {
            Play::Bound(_) => true,
            Play::Reported => self.class == Class::Owner,
            Play::Held | Play::Done => false,
        })
    }

    /// 外来的轮：头一段的编号照核心那一轮的序号（`M<turn>`）。
    pub(super) fn foreign(id: u64, now: u64, turn: u64, typed: bool) -> Job {
        let mut job = Job::new(id, now, Origin::Foreign { typed });
        job.base = format!("M{turn}");
        job.turn = Some(turn);
        job
    }

    /// 主人直接说的（场控开的轮里担保了的、外来的轮、主人自己打的字）：闸不管它。
    pub(super) fn direct(&self) -> bool {
        match &self.origin {
            Origin::Floor { direct, .. } => *direct,
            Origin::Foreign { typed } => *typed,
            Origin::Text(_) => self.class == Class::Owner,
        }
    }

    /// 还在写（分派了、还没到终态）。
    pub(super) fn live(&self) -> bool {
        matches!(self.write, Write::Responding | Write::Running)
    }

    pub(super) fn on_main(&self) -> bool {
        self.place == Place::Main
    }

    /// 它的会话：在主线上的是主线（由调用者给），还没开过轮的没有。
    pub(super) fn session(&self, main: Option<&str>) -> Option<String> {
        match self.place {
            Place::Main => main.map(str::to_string),
            Place::None => None,
        }
    }

    /// 到了终态，段也都到头了。
    pub(super) fn finished(&self) -> bool {
        matches!(self.write, Write::Ended | Write::Failed(_))
            && self.segments.iter().all(|seg| seg.play == Play::Done)
    }

    /// 算不算没播完的（`busy` 数它）：还没让出场的，或者手里有报好了、开了轮的段的。
    pub(super) fn counts(&self) -> bool {
        self.yielded.is_none()
            || self
                .segments
                .iter()
                .any(|seg| matches!(seg.play, Play::Reported | Play::Bound(_)))
    }

    /// 有过一段开了轮（场控为它开过一轮）。
    pub(super) fn had_round(&self) -> bool {
        self.segments.iter().any(|seg| seg.round.is_some())
    }

    pub(super) fn bound(&self, round: u64) -> bool {
        self.segments
            .iter()
            .any(|seg| seg.play == Play::Bound(round))
    }

    /// 有过的场控的轮。
    pub(super) fn rounds(&self) -> impl Iterator<Item = u64> {
        self.segments.iter().filter_map(|seg| seg.round)
    }

    /// 有过场控的轮 `round` 的段（绑着的、到头了的）。
    pub(super) fn has_round(&self, round: u64) -> bool {
        self.segments.iter().any(|seg| seg.round == Some(round))
    }

    pub(super) fn done(&mut self, round: u64) {
        for seg in &mut self.segments {
            if seg.play == Play::Bound(round) {
                seg.play = Play::Done;
            }
        }
    }

    /// 主线上写好了、还没开轮的段的字（「让它停」时记「没说出来」）。
    pub(super) fn unsaid(&self) -> Vec<String> {
        self.segments
            .iter()
            .filter(|seg| matches!(seg.play, Play::Held | Play::Reported))
            .map(Segment::words)
            .filter(|text| !text.trim().is_empty())
            .collect()
    }

    /// 开着的段；没有的（让出场以后、外来的轮还没写字）建一个后续（外来的轮的头一段是 `M<turn>`）。
    /// `heard`：要写的听过并进来的头几句（施工 LV-83）。
    fn open(&mut self, heard: u32) -> Option<&mut Segment> {
        if self
            .segments
            .last()
            .is_none_or(|seg| seg.closed || seg.play == Play::Done)
        {
            let id = if self.segments.is_empty() && matches!(self.origin, Origin::Foreign { .. }) {
                self.base.clone()
            } else {
                self.follows += 1;
                format!("{}+{}", self.base, self.follows)
            };
            let mut seg = Segment::new(id, Born::Fresh);
            seg.splitter = self.splitter.clone();
            seg.heard = heard;
            self.segments.push(seg);
        }
        self.segments.last_mut()
    }

    /// 核心那一轮开始了：绑着的开着的段交 `Started`。
    pub(super) fn started(&mut self, out: &mut Vec<Do>) {
        if self.write == Write::Responding {
            self.write = Write::Running;
        }
        if let Some(seg) = self.segments.last_mut()
            && !seg.closed
            && !seg.started
            && let Play::Bound(round) = seg.play
        {
            seg.started = true;
            out.push(Do::Think(Thought::Started { round }));
        }
    }

    /// 写出了一段字。
    pub(super) fn text(&mut self, text: String, out: &mut Vec<Do>) {
        if self.cut {
            return;
        }
        let heard = self.turn_page(false, out);
        let Some(seg) = self.open(heard) else {
            return;
        };
        if let Play::Bound(round) = seg.play {
            out.push(Do::Think(Thought::Text { round, text }));
            return;
        }
        let sentences = seg.splitter.push(&text);
        match seg.items.last_mut() {
            Some(Item::Text(last)) => last.push_str(&text),
            _ => seg.items.push(Item::Text(text)),
        }
        if sentences.iter().any(|sentence| speaks(sentence)) {
            self.speakable(out);
        }
    }

    /// 一条回答（一次 `message.assistant`）写完了，这一段还开着（调了朗读工具、有话并进来接着写）：下一条从头看，场景里又从它的
    /// 头一段念起（施工 LV-81）。不在场景里的照旧接着切。
    pub(super) fn written(&mut self, out: &mut Vec<Do>) {
        let (brief, cut) = (self.splitter.is_brief(), self.cut);
        let Some(seg) = self
            .segments
            .last_mut()
            .filter(|seg| brief && !cut && !seg.closed && seg.play != Play::Done)
        else {
            return;
        };
        if let Play::Bound(round) = seg.play {
            out.push(Do::Think(Thought::Next { round }));
            return;
        }
        let rest = seg.splitter.finish();
        seg.items.push(Item::Next);
        if rest.iter().any(|sentence| speaks(sentence)) {
            self.speakable(out);
        }
    }

    /// 朗读工具的语音：算完整的一句。
    pub(super) fn voice(&mut self, text: String, clip: Clip, out: &mut Vec<Do>) {
        if self.cut {
            return;
        }
        let heard = self.turn_page(true, out);
        let Some(seg) = self.open(heard) else {
            return;
        };
        if let Play::Bound(round) = seg.play {
            out.push(Do::Voice { round, text, clip });
            return;
        }
        seg.items.push(Item::Voice(text, clip));
        self.speakable(out);
    }

    /// 一批工具开始了：还不知道调的是什么，先记下（施工 LV-43：朗读工具 `say` 不算让出场，要等这一批的 `message.assistant`）。
    pub(super) fn tool_started(&mut self) {
        if self.cut || self.tools != Tools::Idle {
            return;
        }
        self.tools = Tools::Pending;
    }

    /// 这一批的 `message.assistant` 到了：调的全是 `say` 的不让出场（它交来的语音是这一段自己的话）；别的让出场（开着的段
    /// 收尾），让出场以后再来的数批数，不是主人直接说的超过 `limit` 交回要收住。
    pub(super) fn tools_named(
        &mut self,
        all_say: bool,
        now: u64,
        limit: u32,
        out: &mut Vec<Do>,
    ) -> Option<Why> {
        if self.tools != Tools::Pending {
            return None;
        }
        self.tools = Tools::Open;
        if all_say {
            return None;
        }
        match self.yielded {
            Some(_) => {
                self.steps = self.steps.saturating_add(1);
                if !self.direct() && self.steps > limit {
                    return Some(Why::Runaway);
                }
            }
            None => self.yielded = Some(now),
        }
        self.close_open(out);
        None
    }

    pub(super) fn tool_returned(&mut self) {
        self.tools = Tools::Idle;
    }

    /// 核心那一轮结束了：开着的段收尾。人的话正要并进去的（施工 LV-83），等核心为它另开的那一轮。
    pub(super) fn ended(&mut self, now: u64, out: &mut Vec<Do>) {
        self.tools = Tools::Idle;
        self.turn_over(now);
        if !self.wait_for_next() {
            self.finish(out);
        }
    }

    /// 不会再写了：开着的段收尾。
    pub(super) fn finish(&mut self, out: &mut Vec<Do>) {
        if !matches!(self.write, Write::Failed(_)) {
            self.write = Write::Ended;
        }
        self.close_open(out);
        self.settle_joined(out);
    }
}
