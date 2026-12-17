//! 致谢带上名字：付费的文字带着「必须说到的词」。回它的那一轮结束时，把这一轮完整播出去的句子连起来，按读音比（LV-2 的
//! 比法，[`crate::named`]）有没有说到每一个词。有没说到的，紧接着再开始一轮，原因是「补上名字」；同一条付费文字最多补一次
//! （补的那一轮不再检查）。
//!
//! 施工 LV-36 起一个付费单位一轮：致谢只查付费单位自己那一轮（它的头一段），宿主建的后续不查。LV-21 的「在别的轮进行当中
//! 写进来、当场谢过的不补」删了：正在播的那一轮是另一个单位，它的模型没见过这条付费文字。

use super::round::Round;
use super::{Floor, POSTS_MAX, note, push_capped};
use crate::{Action, Odd, What, Why};

impl Floor {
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
