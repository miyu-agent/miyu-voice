//! 假的核心接到开发包的 `FakeCore` 上：两个会话各一个，调用一到就查有没有开错、停错。哪一轮的调用照日志里紧挨着的那一笔认。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use miyu_ext::FakeCore;
use serde_json::{Value, json};

use crate::host::journal::Journal;
use crate::host::round::tests::random::core::{By, Core, Turn};
use crate::host::round::{FOREIGN, Respond};

/// 自己的会话、场景的会话。
pub(super) const HOME: &str = "s1";
pub(super) const LIVE: &str = "live-1";

/// 照参数、日志里紧挨着的那一笔答一次调用。
type Answer = fn(&mut Sims, &Value, &Value) -> Result<Value, Value>;

pub(super) struct Sims {
    pub(super) cores: BTreeMap<&'static str, Core>,
    /// 这一回的调用核心不收。
    pub(super) refuses: bool,
    /// 做手上这一件叫了几次核心。
    pub(super) calls: usize,
    /// 不该有的事。
    pub(super) faults: Vec<String>,
    /// 报给引擎的、外面开的每一轮：开它的那一条、报的时候会话记到了第几号。这中间自己开的轮（推送晚到，不知道外面先开过一轮）
    /// 归它接着念，打断它就是停这些。
    pub(super) foreign: BTreeMap<u64, (u64, u64)>,
    /// 停错了外面刚开的几次。
    pub(super) wrong: usize,
    /// 换走会话的时候还没停稳的几轮；很快又换回来的，会并进它：它停稳了这一轮报出错，再试一次。撞上了几次。
    pub(super) left: BTreeSet<u64>,
    pub(super) returned: usize,
    /// 打断了、正在改文件的，停稳了才结束：哪个会话的哪一轮。
    pub(super) halting: Vec<(&'static str, u64)>,
}

fn refusal(reason: &str) -> Value {
    json!({"code": -32010, "message": "no", "data": {"reason": reason}})
}

fn numbers(value: &Value) -> Vec<u64> {
    let all = value.as_array().into_iter().flatten();
    all.filter_map(Value::as_u64).collect()
}

/// 参数里写的是哪个会话。
fn named(params: &Value) -> &'static str {
    if params["session"] == LIVE {
        LIVE
    } else {
        HOME
    }
}

/// `turn` 是不是第 `round` 轮的：它的话开的、并进了它的，或者归外面开的这一轮接着念的。
fn owns(foreign: &BTreeMap<u64, (u64, u64)>, round: u64, turn: &Turn) -> bool {
    let taken = foreign.get(&round).is_some_and(|(since, until)| {
        let its = |id: &u64| since < id && id <= until;
        its(&turn.id) || turn.after.iter().any(its)
    });
    taken || turn.rounds.contains(&round)
}

impl Sims {
    /// 序号两边不重：编号只看序号。
    pub(super) fn serve(fake: &FakeCore, journal: &Arc<Journal>) -> Arc<Mutex<Sims>> {
        let mut cores: BTreeMap<_, _> = [HOME, LIVE]
            .map(|name| (name, Core::new(name.to_string())))
            .into();
        cores.get_mut(LIVE).unwrap().seq = 1 << 24;
        let sims = Arc::new(Mutex::new(Sims {
            cores,
            refuses: false,
            calls: 0,
            faults: Vec::new(),
            foreign: BTreeMap::new(),
            wrong: 0,
            left: BTreeSet::new(),
            returned: 0,
            halting: Vec::new(),
        }));
        let methods: [(&str, Answer); 3] = [
            ("session.send", Sims::send),
            ("session.respond", Sims::respond),
            ("session.interrupt", Sims::interrupt),
        ];
        for (method, answer) in methods {
            let (sims, journal) = (Arc::clone(&sims), Arc::clone(journal));
            fake.answer(method, move |params| {
                let note = journal.recent().pop().unwrap_or_default();
                let note = serde_json::from_str(&note).unwrap_or_default();
                let mut sims = sims.lock().unwrap();
                sims.calls += 1;
                answer(&mut sims, params, &note)
            });
        }
        fake.answer("venue.session", |_| {
            Ok(json!({"session": HOME, "created": false}))
        });
        sims
    }

    fn send(&mut self, params: &Value, _: &Value) -> Result<Value, Value> {
        if self.refuses {
            return Err(refusal("too_large"));
        }
        let core = self.cores.get_mut(named(params)).unwrap();
        Ok(json!({"events": [core.next()]}))
    }

    fn respond(&mut self, params: &Value, note: &Value) -> Result<Value, Value> {
        let core = self.cores.get_mut(named(params)).unwrap();
        let round = note["round"].as_u64().unwrap_or_default();
        let joins = note["join"] == true;
        let respond = Respond {
            round,
            to: numbers(&params["to"]),
            fact: params["facts"].is_array().then(String::new),
            ..Respond::default()
        };
        if note["kind"] != "respond" || (respond.to.is_empty() && respond.fact.is_none()) {
            self.faults.push(format!("认不出是哪一轮：{note} {params}"));
            return Err(refusal("bad_params"));
        }
        if self.refuses {
            return Err(refusal("busy"));
        }
        if let Some(running) = core.running.as_ref().filter(|one| one.by == By::Host)
            && !(joins && owns(&self.foreign, round, running))
        {
            if self.left.contains(&running.id) {
                self.returned += 1;
            } else {
                let fault = format!("第 {round} 轮进了还没停的一轮（并 {joins}）：{running:?}");
                self.faults.push(fault);
            }
        }
        if respond.to.iter().any(|seq| core.answered.contains(seq)) {
            self.faults.push(format!("当过触发了：{params}"));
            return Err(refusal("bad_params"));
        }
        Ok(json!({"events": core.respond(&respond)}))
    }

    fn interrupt(&mut self, params: &Value, note: &Value) -> Result<Value, Value> {
        let name = named(params);
        let core = self.cores.get_mut(name).unwrap();
        let Some(running) = &core.running else {
            return Err(refusal("not_running"));
        };
        let round = note["round"].as_u64().unwrap_or_default();
        if !owns(&self.foreign, round, running) {
            if running.by == By::Host {
                self.faults
                    .push(format!("第 {round} 轮停错了：{running:?}"));
            } else if round < FOREIGN {
                self.wrong += 1;
            }
        }
        let turn = running.id;
        if core.settles() {
            self.halting.push((name, turn));
        } else {
            core.end("interrupted", "module");
        }
        Ok(json!({}))
    }
}
