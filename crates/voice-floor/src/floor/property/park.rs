//! 性质测试的检查（施工 LV-47）：被人声打断、留着的文字单位（付费、点名、普通、主人、补上名字）最后要么播完（收尾），
//! 要么被「让它停」、换会话、收住、说够了、「对它说」打开时作废，普通的、点名的留着超过 20 秒也作废（施工 LV-70），不会悄悄
//! 消失；打断它的人说了话的也作废（施工 LV-76，另见 `cutoff.rs`）；只有能留着的原因才留着；接着说的只能是留着的。

use std::collections::BTreeMap;

use super::Item;
use crate::{Action, Event, Reason, What, Why};

/// 照记录核对；`before` 以前留着的到记录结束还没有着落的算问题。
pub(super) fn check_parked(record: &[(u64, Item)], before: u64) -> Vec<String> {
    let mut problems = Vec::new();
    let mut reasons: BTreeMap<u64, Reason> = BTreeMap::new();
    // 留着、还没有着落的文字单位的轮：轮、留下的时刻。
    let mut open: BTreeMap<u64, u64> = BTreeMap::new();
    let mut parked: BTreeMap<u64, bool> = BTreeMap::new();
    let mut voice_end: Option<u64> = None;
    for (at, item) in record {
        let action = match item {
            Item::In(Event::Quiet { at: end }) => {
                let end = (*end).min(*at);
                voice_end = Some(voice_end.map_or(end, |before| before.max(end)));
                continue;
            }
            Item::In(_) => continue,
            Item::Out(action) => action,
        };
        match action {
            Action::Start(start) => {
                reasons.insert(start.round, start.reason);
            }
            Action::Park { round } => {
                parked.insert(*round, true);
            }
            Action::Resume { round } => {
                if parked.insert(*round, false) != Some(true) {
                    problems.push(format!("{at}: resumed round {round} that was not parked"));
                }
                // 接着说的文字单位的轮照样要人声静够。
                if let Some(reason) = reasons.get(round) {
                    super::check::check_settled(*at, *reason, voice_end, &mut problems);
                }
            }
            Action::Log(note) => match note.what {
                // 调工具的时候挪到一边的（施工 LV-83）另有检查（`revise.rs`）。
                What::Park(round) if note.why == Why::Revised => {
                    open.remove(&round);
                }
                What::Park(round) => match reasons.get(&round).copied() {
                    reason @ (Some(Reason::Unsure | Reason::Silence) | None) => {
                        problems.push(format!("{at}: parked round {round} ({reason:?})"));
                    }
                    Some(Reason::Addressed | Reason::CutOff) => {}
                    Some(_) => {
                        open.entry(round).or_insert(*at);
                    }
                },
                What::Finish(round) => {
                    open.remove(&round);
                }
                What::Interrupt(round) if open.contains_key(&round) => {
                    if matches!(
                        note.why,
                        Why::Hush
                            | Why::Revised
                            | Why::Switch
                            | Why::Cancel
                            | Why::Capped
                            | Why::AddressOn
                            | Why::Heard
                    ) || note.why == Why::Late
                        && matches!(reasons.get(&round), Some(Reason::Named | Reason::Plain))
                        && open.get(&round).is_some_and(|since| *at >= since + 20_000)
                    {
                        // 普通的、点名的留着超过 20 秒作废（施工 LV-70）。
                        open.remove(&round);
                    } else {
                        problems.push(format!(
                            "{at}: parked round {round} dropped because {:?}",
                            note.why
                        ));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    for (round, at) in open {
        if at < before {
            problems.push(format!(
                "round {round} parked at {at} was never played out or cleared"
            ));
        }
    }
    problems
}
