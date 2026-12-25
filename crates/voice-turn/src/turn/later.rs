//! 规则 7 到 9：一轮怎么收尾、出错、外面开的一轮。

use super::Turn;
use crate::round::{From, Item, Round, State, Told};
use crate::{AGAIN_MAX, Action, Outcome, RETRY_MS};

impl Turn {
    // ---- 规则 7：弹幕、付费的，念完过一整句、念出名字，才算回过 ----

    /// 这一轮要回的都该有结局了；弹幕、付费的另看念完过一整句没有，付费的再看念没念到名字。`stopped` 是让它停的。
    pub(super) fn close(&mut self, round: Round, stopped: bool) {
        let outcome = match (stopped, round.told) {
            (true, _) => Outcome::Dropped,
            (_, Told::No) => Outcome::Silent,
            _ => Outcome::Answered,
        };
        let unheard = !stopped && round.told == Told::Cut && round.read.is_empty();
        let mut back = Vec::new();
        for mut item in round.items {
            let names = item.paid.as_deref().unwrap_or_default();
            let read = |name: &String| round.read.iter().any(|text| text.contains(name.as_str()));
            item.unheard = unheard && item.from == From::Chat;
            let owed = item.unheard || !names.is_empty() || (stopped && item.paid.is_some());
            if !names.is_empty() && names.iter().all(read) {
                self.settle(item.id, Outcome::Answered);
            } else if !owed {
                self.settle(item.id, outcome);
            } else if item.again == AGAIN_MAX {
                self.settle(item.id, Outcome::Dropped);
            } else {
                item.again += 1;
                back.push(item);
            }
        }
        self.give_back(back);
    }

    // ---- 规则 8：一轮出错 ----

    pub(super) fn fail(&mut self, now: u64) {
        let failed = self.failed;
        let retry =
            |round: &mut Round| !failed && round.told == Told::No && round.working.is_none();
        if let Some(round) = self.round.take_if(retry) {
            self.failed = true;
            self.retry = Some(now + RETRY_MS);
            self.give_back(round.unsaid());
        } else if let Some(round) = &mut self.round {
            round.over = true;
            round.tells(Told::Yes);
        }
    }

    // ---- 规则 9：外面开的一轮 ----

    pub(super) fn foreign(&mut self, id: u64, item: Item) {
        if item.owner {
            self.end_quiet();
        }
        if self.quiet.is_some() {
            self.out.push(Action::Interrupt { round: id });
            return self.fresh.push(item);
        }
        if self.state() == State::Think {
            self.void();
        }
        let mut round = self.interrupt().unwrap_or_default();
        // 还不知道并进去没有的，再并一次。
        let joining = std::mem::take(&mut round.joining);
        let again = |one: &mut Item| joining.contains(&one.id);
        self.fresh.extend(round.items.extract_if(.., again));
        round.items.push(item);
        self.round = Some(Round {
            id,
            foreign: true,
            working: None,
            over: false,
            ..round
        });
        self.join_heard();
    }
}
