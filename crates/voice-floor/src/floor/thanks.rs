//! 致谢带上名字：付费的文字带着「必须说到的词」。回它的那一轮结束时，把这一轮完整播出去的句子连起来，按读音比（LV-2 的
//! 比法，[`crate::named`]）有没有说到每一个词。有没说到的，紧接着再开始一轮，原因是「补上名字」；同一条付费文字最多补一次
//! （补的那一轮不再检查）。
//!
//! 已经谢过的不再补（施工 LV-21）：付费的文字在一轮进行当中写进来（这一轮已经开始、后端还没说结束），模型在这一轮里已经
//! 看得到它，常常当场就谢了。这一轮收尾时，用同一个比法比这一轮从文字来的时候起完整播出去的句子：每一个词都说到了的，这条
//! 文字记成已经谢过。它照旧引起下一轮（付费的规则不变），只是那一轮不再看致谢。

use super::round::{Ending, Round};
use super::start::PaidPost;
use super::{Floor, POSTS_MAX, note, push_capped};
use crate::{Action, Odd, What, Why};

impl Floor {
    /// 一条付费文字写进来了：正在跑、后端还没说结束的那一轮记下它，从这时起留着播出去的句子。
    pub(super) fn seen_during(&mut self, post: &PaidPost) {
        if post.words.is_empty() {
            return;
        }
        if let Some(round) = self
            .round
            .as_mut()
            .filter(|round| round.ending == Ending::No)
            && round.seen.len() < POSTS_MAX
        {
            round.seen.push(post.clone());
        }
    }

    /// 这一轮收尾：进行当中写进来的付费文字，这一轮说到了每一个词的，记成已经谢过（还在等着的那一条上）。
    pub(super) fn check_seen(&mut self, round: &Round) {
        for seen in &round.seen {
            if !said_all(&round.text, &seen.words) {
                continue;
            }
            if let Some(post) = self
                .pending
                .paid
                .iter_mut()
                .find(|post| post.id == seen.id && post.at == seen.at)
            {
                post.thanked = true;
            }
        }
    }

    /// 看这一轮该致谢的那几条有没有都说到；没说到的记下来，下一个空档最先开始补的那一轮。
    pub(super) fn check_thanks(&mut self, round: &Round, out: &mut Vec<Action>) {
        let missing: Vec<_> = round
            .owed
            .iter()
            .filter(|post| !said_all(&round.text, &post.words))
            .cloned()
            .collect();
        if missing.is_empty() {
            return;
        }
        let count = missing.len();
        let mut dropped = false;
        for post in missing {
            dropped |= push_capped(&mut self.pending.owed, post, POSTS_MAX);
        }
        if dropped {
            note(out, What::Ignore, Why::Odd(Odd::TooMany), 0);
        }
        note(out, What::Owe(count), Why::Missing, 0);
    }
}

/// `text` 里有没有按读音说到 `words` 的每一个词。
fn said_all(text: &str, words: &[String]) -> bool {
    words.iter().all(|word| crate::named(text, &[word]))
}

#[cfg(test)]
mod tests;
