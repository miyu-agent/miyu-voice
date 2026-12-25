//! 还没有结局的每一条内容（从 `desk.rs` 拆出来，施工 LV-79）：听到的话记进会话、拿到序号，文字参与者的带着序号来；引擎照编号说开
//! 哪几条、并哪一条，这里换成序号和「当前情况」那一句。

use serde_json::json;
use voice_engine::{Heard, Line};
use voice_hear::Confidence;

use super::{Desk, Hitch, Unanswered, gone, lock};
use crate::host::round::{Open, Tell};
use crate::host::words;
use crate::host::words::since::{Item, Kind, since};

/// 文字参与者的一条（`conversation.write`）。
#[derive(Debug, Clone)]
pub struct Text {
    /// 记在哪个会话里。
    pub session: String,
    /// 它的序号，也是交给引擎的编号。
    pub seq: u64,
    /// 是什么、叫没叫名字。
    pub item: Item,
    /// 主人自己打的（`external` 是场景的 `owner`，施工 LV-79）。
    pub owner: bool,
}

/// 记进会话的一条。
#[derive(Debug, Clone)]
pub(super) struct Booked {
    pub(super) seq: u64,
    item: Item,
    /// 什么时候来的（`Desk` 的钟）。
    came: u64,
    /// 主人说的：声音认出来的主人、把握「确定」，或者主人自己打的字（施工 LV-79：回的全是它的轮，要画面时才担保）。
    pub(super) owner: bool,
}

impl Booked {
    /// 开了外面那一轮的一条。
    pub(super) fn outside(seq: u64, kind: Kind, came: u64) -> Booked {
        let item = Item {
            kind,
            msg: String::new(),
            named: false,
            pressed: false,
            unheard: false,
            waited: 0,
        };
        Booked {
            seq,
            item,
            came,
            owner: kind == Kind::Typed,
        }
    }

    /// 叫了它的名字，或者按了「对它说」。
    fn called(&self) -> bool {
        self.item.named || self.item.pressed
    }
}

impl Desk {
    /// 平台上的身份：主人是这个场所里主人的身份，别人是 `<前缀>:<写法>`。
    fn identity(&self, speaker: &str) -> String {
        // 主人私聊（施工 LV-55）：只有主人一个对方，谁说的都照主人记。
        if self.shared.private() || self.is_owner(speaker) {
            self.place.owner.clone()
        } else {
            format!("{}:{speaker}", self.place.prefix)
        }
    }

    /// 记成旁听；会话没了的重开一次、重发一次（场景里的会话没了：回到自己的会话，这一句不重发）。
    pub(super) fn record(&mut self, id: u64, line: &Line) {
        self.sent += 1;
        let external = self.identity(&line.speaker);
        let name = written(line);
        let msg = format!("{}-{}", self.stamp, self.sent);
        let params = |session: &str| {
            json!({"session": session, "text": line.text, "as": {"external": external},
                   "venue": {"msg": msg, "ambient": true, "name": name}})
        };
        let Some(session) = self.session() else {
            return;
        };
        let mut sent = self.call("session.send", params(&session));
        if let Err(error) = &sent
            && gone(error)
        {
            if lock(&self.shared.scene).is_some() {
                self.lost_scene();
                return;
            }
            if self.open().is_ok()
                && let Some(session) = self.session()
            {
                sent = self.call("session.send", params(&session));
            }
        }
        let sent = match sent {
            Ok(answer) => answer,
            Err(error) => {
                // 交不给 AI（施工 LV-55：语音助手照它弹「交不给 Miyu」）。
                if let Some(hitch) = self.shared.hitch.get() {
                    hitch(Hitch::Sending(error));
                }
                return;
            }
        };
        let Some(seq) = sent["events"][0].as_u64() else {
            return;
        };
        let owner = self.is_owner(&line.speaker) && line.confidence == Confidence::Sure;
        let item = Item {
            kind: Kind::Spoken,
            msg,
            named: line.named,
            pressed: line.pressed,
            unheard: false,
            waited: 0,
        };
        self.book(id, seq, item, owner);
    }

    /// 文字参与者来了一条；换了会话以后才轮到的不要。
    pub(super) fn text(&mut self, text: Text) {
        let Text {
            session,
            seq,
            item,
            owner,
        } = text;
        if lock(&self.shared.session).as_deref() == Some(session.as_str()) {
            self.book(seq, seq, item, owner);
        }
    }

    fn book(&mut self, id: u64, seq: u64, item: Item, owner: bool) {
        let came = (self.clock)();
        let line = Booked {
            seq,
            item,
            came,
            owner,
        };
        self.lines.insert(id, line);
    }

    /// 引擎开了一轮：`items` 一起交给它，`names` 是要补的名字，`unheard` 是上一次的回答没有人听到的几条。没记进会话的几条不算；一条都没有的开不了。
    pub(super) fn begin(&mut self, round: u64, items: &[u64], names: &[String], unheard: &[u64]) {
        let of = items
            .iter()
            .filter_map(|id| Some((id, self.lines.get(id)?)));
        let of: Vec<(&u64, &Booked)> = of.collect();
        let now = (self.clock)();
        let items = of.iter().map(|(id, line)| Item {
            waited: now.saturating_sub(line.came) / 1000,
            unheard: unheard.contains(id),
            ..line.item.clone()
        });
        let items: Vec<Item> = items.collect();
        let lines: Vec<&Booked> = of.iter().map(|(_, line)| *line).collect();
        // 唤醒词对话里没有 `stay_silent`，也不写「当前情况」。
        let talk = self.shared.talk();
        let Some(note) = since(&items, if talk { &[] } else { names }, !talk) else {
            self.journal.note("lines_gone", json!({"round": round}));
            return self.tell(round, Tell::Failed);
        };
        let open = Open {
            round,
            note,
            tail: !talk,
            direct: self.direct(&lines),
            lines: lines.iter().map(|line| line.seq).collect(),
        };
        self.feed(|rounds| rounds.open(open));
    }

    /// 把一句话并进一轮。没记进会话的并不了：引擎就当那一轮结束了，所以真的停下它。
    pub(super) fn join(&mut self, round: u64, id: u64) {
        if let Some(line) = self.lines.get(&id) {
            let (seq, direct) = (line.seq, self.direct(&[line]));
            return self.feed(|rounds| rounds.join(round, id, seq, direct));
        }
        self.tell(round, Tell::Joined { id, joined: false });
        self.feed(|rounds| rounds.interrupt(round));
    }

    /// 能不能向核心担保这几条是主人直接叫 AI 做的（`session.respond` 的 `direct`，施工 LV-12）：全是主人说的，并且叫了名字或者按了键；
    /// 唤醒词对话里都是对它说的。
    fn direct(&self, lines: &[&Booked]) -> bool {
        lines.iter().all(|line| line.owner)
            && (self.shared.talk() || lines.iter().any(|line| line.called()))
    }

    /// 没念完的：攒着，开下一轮以前记（施工 LV-76：由它听过以后自己决定接着说什么）。
    pub(super) fn cut(&mut self, heard: Option<&Heard>, unsaid: &[String], lost: &[String]) {
        if let Some(heard) = heard {
            return self.facts.push(words::interrupted(heard, unsaid));
        }
        let of = [
            (lost, words::lost as fn(&[String]) -> String),
            (unsaid, words::unsaid),
        ];
        let of = of.iter().filter(|(texts, _)| !texts.is_empty());
        self.facts.extend(of.map(|(texts, fact)| fact(texts)));
    }

    /// 一条有结局了：没有回的文字推字幕事件 `dropped`。
    pub(super) fn settle(&mut self, id: u64, lost: Option<Unanswered>) {
        let Some(line) = self.lines.remove(&id) else {
            return;
        };
        let paid = line.item.kind == Kind::Paid;
        if let Some(lost) = lost.filter(|_| id < super::SPOKEN) {
            let why = match lost {
                Unanswered::Silent => "silent",
                Unanswered::Stopped => "stopped",
                Unanswered::Switched => "switched",
                Unanswered::Late if paid => "failed",
                Unanswered::Late => "late",
            };
            self.shared
                .notify(json!({"kind": "dropped", "seq": line.seq, "why": why}));
        }
    }

    /// 几条文字还没有结局、有没有一轮在写：`conversation.status` 报。
    pub(super) fn count(&self) {
        let texts = self.lines.range(..super::SPOKEN).count();
        *lock(&self.shared.load) = (texts, usize::from(self.rounds.busy()));
    }
}

/// 这一行的说话人在会话里怎么写：认人的把握是「可能」的，名字后面加 `?`（例如 `阿明?`）；认不出的照旧是 `?`。
fn written(line: &Line) -> String {
    if line.confidence == Confidence::Likely && !line.speaker.ends_with('?') {
        format!("{}?", line.speaker)
    } else {
        line.speaker.clone()
    }
}
