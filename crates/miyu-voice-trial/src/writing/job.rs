//! 一件活和它的段（施工 LV-37）：存字、判第一句、报好、让出场、后续、绑上时照先后交、收尾、收住。

use voice_engine::{Clip, Splitter, Thought};
use voice_floor::Reason;

use super::{Class, Do, Text, Why};

mod bind;

/// 一件活是从哪来的。
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Origin {
    /// 一条文字。
    Text(Text),
    /// 场控开的一轮。
    Floor {
        reason: Reason,
        seqs: Vec<u64>,
        direct: bool,
        round: u64,
    },
    /// 主线上不是宿主开的一轮（外来的轮）。
    Foreign,
}

/// 一件活写到哪了。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Write {
    /// 等线。
    Waiting,
    /// 分叉一条支线的四小步。
    Forking,
    Subscribing,
    Copying,
    /// 开轮的请求发出去了。
    Responding,
    /// 核心那一轮在跑。
    Running,
    /// 核心那一轮结束了。
    Ended,
    /// 开不成、被收住了。
    Failed(Why),
}

/// 一件活占着哪条线。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Place {
    None,
    Main,
    /// 支线；还在分叉的是 `None`。
    Lane(Option<String>),
}

/// 一段播到哪了。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Play {
    /// 还没有完整的一句。
    Held,
    /// 报好了，等场控开轮。
    Reported,
    /// 场控开了轮（场控的轮）。
    Bound(u64),
    /// 到头了、撤掉了。
    Done,
}

/// 存着的、还没交给引擎的。
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Item {
    Text(String),
    Voice(String, Clip),
}

/// 一段在场控那边是怎么来的。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Born {
    /// 文字的头一段：交文字时场控就建了，没有一句就收尾时要撤。
    Written,
    /// 后续、外来的轮的头一段：场控还没有它，报好以前先建。
    Fresh,
    /// 场控开的轮：一开始就绑着。
    Opened,
}

/// 一段：场控里的一个单位。
#[derive(Debug, Clone)]
pub(super) struct Segment {
    pub(super) id: String,
    born: Born,
    items: Vec<Item>,
    splitter: Splitter,
    pub(super) play: Play,
    /// 场控的轮（绑上过的）。
    round: Option<u64>,
    /// 这一段不会再有字了（让出场、轮结束、收住）。
    closed: bool,
    /// 交过 `Started` 了。
    started: bool,
}

impl Segment {
    fn new(id: String, born: Born) -> Segment {
        Segment {
            id,
            born,
            items: Vec::new(),
            splitter: Splitter::default(),
            play: Play::Held,
            round: None,
            closed: false,
            started: false,
        }
    }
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
    /// 分叉、订阅、开轮失败了几次。
    pub(super) retries: u32,
    /// 等抄完再并进的几行（主线序号）和是不是主人直接说的。
    pub(super) merge: Option<(Vec<u64>, bool)>,
    /// 开轮回应的 `events`（认只带事实的那一轮，施工 LV-43）。
    pub(super) answer: Vec<u64>,
    /// 工具：这一批开始了、调的是什么还不知道（等这一批的 `message.assistant`，施工 LV-43），或者开着还没回来。
    tools: Tools,
}

impl Job {
    pub(super) fn new(id: u64, now: u64, origin: Origin) -> Job {
        let (base, class, segments, place, write) = match &origin {
            Origin::Text(text) => {
                let base = format!("T{}", text.seq);
                let first = Segment::new(base.clone(), Born::Written);
                (base, text.class, vec![first], Place::None, Write::Waiting)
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
            Origin::Foreign => (
                format!("M{id}"),
                Class::Owner,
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
            follows: 0,
            yielded: None,
            steps: 0,
            cut: false,
            last_event: now,
            reported: false,
            turn: None,
            retries: 0,
            merge: None,
            answer: Vec::new(),
            tools: Tools::Idle,
        }
    }

    /// 外来的轮：头一段的编号照核心那一轮的序号（`M<turn>`）。
    pub(super) fn foreign(id: u64, now: u64, turn: u64) -> Job {
        let mut job = Job::new(id, now, Origin::Foreign);
        job.base = format!("M{turn}");
        job.turn = Some(turn);
        job
    }

    /// 主人直接说的（场控开的轮里担保了的、外来的轮）：闸不管它。
    pub(super) fn direct(&self) -> bool {
        match &self.origin {
            Origin::Floor { direct, .. } => *direct,
            Origin::Foreign => true,
            Origin::Text(_) => false,
        }
    }

    /// 还在写（分派了、还没到终态）。
    pub(super) fn live(&self) -> bool {
        matches!(
            self.write,
            Write::Forking
                | Write::Subscribing
                | Write::Copying
                | Write::Responding
                | Write::Running
        )
    }

    pub(super) fn on_main(&self) -> bool {
        self.place == Place::Main
    }

    /// 它的会话（主线的由调用者给）。
    pub(super) fn session(&self, main: Option<&str>) -> Option<String> {
        match &self.place {
            Place::Main => main.map(str::to_string),
            Place::Lane(lane) => lane.clone(),
            Place::None => None,
        }
    }

    /// 记回主线时回的人。
    pub(super) fn to(&self) -> Vec<String> {
        match &self.origin {
            Origin::Text(text) => text.external.iter().cloned().collect(),
            _ => Vec::new(),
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
            .map(|seg| {
                seg.items
                    .iter()
                    .map(|item| match item {
                        Item::Text(text) | Item::Voice(text, _) => text.as_str(),
                    })
                    .collect::<String>()
            })
            .filter(|text| !text.trim().is_empty())
            .collect()
    }

    /// 开着的段；没有的（让出场以后、外来的轮还没写字）建一个后续（外来的轮的头一段是 `M<turn>`）。
    fn open(&mut self) -> Option<&mut Segment> {
        if self
            .segments
            .last()
            .is_none_or(|seg| seg.closed || seg.play == Play::Done)
        {
            let id = if self.segments.is_empty() && matches!(self.origin, Origin::Foreign) {
                self.base.clone()
            } else {
                self.follows += 1;
                format!("{}+{}", self.base, self.follows)
            };
            self.segments.push(Segment::new(id, Born::Fresh));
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
        let class = self.class;
        let Some(seg) = self.open() else {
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
            let reported = report(seg, class, out);
            self.reported |= reported;
        }
    }

    /// 朗读工具的语音：算完整的一句。
    pub(super) fn voice(&mut self, text: String, clip: Clip, out: &mut Vec<Do>) {
        if self.cut {
            return;
        }
        let class = self.class;
        let Some(seg) = self.open() else {
            return;
        };
        if let Play::Bound(round) = seg.play {
            out.push(Do::Voice { round, text, clip });
            return;
        }
        seg.items.push(Item::Voice(text, clip));
        let reported = report(seg, class, out);
        self.reported |= reported;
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

    /// 核心那一轮结束了：开着的段收尾。
    pub(super) fn ended(&mut self, out: &mut Vec<Do>) {
        if !matches!(self.write, Write::Failed(_)) {
            self.write = Write::Ended;
        }
        self.tools = Tools::Idle;
        self.close_open(out);
    }

    /// 开着的段收尾：半句切出来；没有一句的撤掉（文字的头一段）或者丢掉（场控还不知道的后续）；报好了的等开轮时补
    /// `Ended`；开了轮的交 `Ended`（手里的播完就收尾）。
    fn close_open(&mut self, out: &mut Vec<Do>) {
        let class = self.class;
        let Some(seg) = self
            .segments
            .last_mut()
            .filter(|seg| !seg.closed && seg.play != Play::Done)
        else {
            return;
        };
        seg.closed = true;
        if matches!(seg.play, Play::Held) {
            let rest = seg.splitter.finish();
            if rest.iter().any(|sentence| speaks(sentence)) {
                self.reported |= report(seg, class, out);
            }
        }
        match seg.play {
            Play::Held => {
                if seg.born == Born::Written {
                    out.push(Do::Withdraw { id: seg.id.clone() });
                }
                seg.play = Play::Done;
            }
            Play::Bound(round) => out.push(Do::Think(Thought::Ended { round })),
            Play::Reported | Play::Done => {}
        }
    }
}

/// 报好一段：后续先建再报；交回报了没有（报过的不再报）。
fn report(seg: &mut Segment, class: Class, out: &mut Vec<Do>) -> bool {
    if seg.play != Play::Held {
        return false;
    }
    seg.play = Play::Reported;
    if seg.born == Born::Fresh {
        out.push(Do::Follow {
            id: seg.id.clone(),
            class,
        });
    }
    out.push(Do::Ready { id: seg.id.clone() });
    true
}

/// 切出来的一句有没有要念的字：去掉括号旁白还有字（`voice_engine::speaks`），并且念得出来。
fn speaks(sentence: &str) -> bool {
    voice_engine::speaks(sentence) && crate::parts::speakable(sentence).is_some()
}
