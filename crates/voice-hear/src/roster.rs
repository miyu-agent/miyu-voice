//! 花名册：登记的人（名字和声纹向量，由调用者交进来）和自动归出来的人（编号、向量的滑动平均、见过几次）。
//! 自动归出来的人有上限（[`crate::Config::auto_max`]），满了以后新开的人顶替最久没有出现的那一个。

use std::fmt;

/// 名字最多留多少个字（按字符算，不按字节）：花名册里的东西都要有上限。
pub const NAME_MAX: usize = 64;

/// 滑动平均最多按多少次算权重：见过很多次以后，新的一段仍然占 1/32，声音慢慢变了也跟得上。
const AVERAGE_CAP: u32 = 32;

/// 是谁。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Who {
    /// 登记的人：调用者交进来的名字。
    Named(String),
    /// 自动归出来的人：从 1 起的编号。
    Auto(u32),
}

impl fmt::Display for Who {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Who::Named(name) => f.write_str(name),
            Who::Auto(number) => write!(f, "#{number}"),
        }
    }
}

/// 花名册里的一个人。
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    /// 是谁。
    pub who: Who,
    /// 声纹向量（长度为 1）。
    pub voice: Vec<f32>,
    /// 这个向量由几段声音平均出来。
    pub seen: u32,
    /// 最近一次出现（登记、新开、被认成某个片段的说话人）时花名册的钟：越大越近。
    pub last: u64,
}

/// 花名册。登记的人只加不删（改名、忘掉名字都留在原来的下标，施工 LV-33）；自动归出来的人满了上限以后，新开的人顶替最久
/// 没有出现的那一个，占它的下标。别的人的下标一直不变。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Roster {
    people: Vec<Person>,
    next_auto: u32,
    /// 每有人出现一次走一格。
    clock: u64,
}

/// 和花名册比的结果：最像的人的下标和相似度，第二像的人的相似度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ranking {
    pub best: usize,
    pub score: f32,
    pub runner_up: Option<f32>,
}

impl Roster {
    /// 空的花名册。
    #[must_use]
    pub fn new() -> Roster {
        Roster::default()
    }

    /// 登记一个人。名字超过 [`NAME_MAX`] 个字的截掉后面的；已经有同名的，换成新的声纹。向量是空的或者全是零的不收，
    /// 交回 `false`。
    pub fn enroll(&mut self, name: &str, voice: &[f32]) -> bool {
        let Some(voice) = unit(voice) else {
            return false;
        };
        let name: String = name.chars().take(NAME_MAX).collect();
        let who = Who::Named(name);
        let last = self.tick();
        if let Some(person) = self.people.iter_mut().find(|person| person.who == who) {
            person.voice = voice;
            person.seen = 1;
            person.last = last;
        } else {
            self.people.push(Person {
                who,
                voice,
                seen: 1,
                last,
            });
        }
        true
    }

    /// 给登记的人改名（施工 LV-33）：声纹、下标不变。没有叫 `from` 的、已经有人叫 `to` 的不改，交回 `false`。`to` 超过
    /// [`NAME_MAX`] 个字的截掉后面的。
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        let to: String = to.chars().take(NAME_MAX).collect();
        let (from, to) = (Who::Named(from.to_string()), Who::Named(to));
        if self.people.iter().any(|person| person.who == to) {
            return false;
        }
        let Some(person) = self.people.iter_mut().find(|person| person.who == from) else {
            return false;
        };
        person.who = to;
        true
    }

    /// 忘掉登记的人的名字（施工 LV-33：删掉一个认识的人）：他成了一个自动归出来的人（新的编号），声纹和下标不变，所以
    /// 正在听的那一段的投票不乱；以后他说话照没登记的人认。没有这个人交回 `false`。
    pub fn forget(&mut self, name: &str) -> bool {
        let who = Who::Named(name.to_string());
        let Some(person) = self.people.iter_mut().find(|person| person.who == who) else {
            return false;
        };
        self.next_auto += 1;
        person.who = Who::Auto(self.next_auto);
        true
    }

    /// 自动新开一个人，交回编号。自动归出来的人已经有 `limit` 个时，新开的人顶替最久没有出现的那一个（占它的下标）；
    /// `limit` 是 0 时不开。
    pub(crate) fn open(&mut self, voice: &[f32], limit: usize) -> Option<Who> {
        let voice = unit(voice)?;
        if limit == 0 {
            return None;
        }
        self.next_auto += 1;
        let who = Who::Auto(self.next_auto);
        let person = Person {
            who: who.clone(),
            voice,
            seen: 1,
            last: self.tick(),
        };
        let autos = self
            .people
            .iter()
            .filter(|person| matches!(person.who, Who::Auto(_)))
            .count();
        let oldest = self
            .people
            .iter()
            .enumerate()
            .filter(|(_, person)| matches!(person.who, Who::Auto(_)))
            .min_by_key(|(_, person)| person.last)
            .map(|(index, _)| index);
        match oldest {
            Some(index) if autos >= limit => self.people[index] = person,
            _ => self.people.push(person),
        }
        Some(who)
    }

    /// 记下某个人刚出现过（被认成一个片段的说话人）。
    pub(crate) fn touch(&mut self, who: &Who) {
        let now = self.tick();
        if let Some(person) = self.people.iter_mut().find(|person| &person.who == who) {
            person.last = now;
        }
    }

    /// 钟走一格，交回走以后的值。
    fn tick(&mut self) -> u64 {
        self.clock = self.clock.saturating_add(1);
        self.clock
    }

    /// 把一段声音的声纹并进某个人的声纹（滑动平均），交回并进去没有。没有这个人、向量长度对不上的交回 `false`。
    pub fn add_voice(&mut self, who: &Who, voice: &[f32]) -> bool {
        let Some(voice) = unit(voice) else {
            return false;
        };
        let Some(person) = self.people.iter_mut().find(|person| &person.who == who) else {
            return false;
        };
        if person.voice.len() != voice.len() {
            return false;
        }
        let weight = 1.0 / f32_from(person.seen.min(AVERAGE_CAP - 1) + 1);
        let mixed: Vec<f32> = person
            .voice
            .iter()
            .zip(&voice)
            .map(|(old, new)| old * (1.0 - weight) + new * weight)
            .collect();
        if let Some(mixed) = unit(&mixed) {
            person.voice = mixed;
            person.seen = person.seen.saturating_add(1);
        }
        true
    }

    /// 花名册里的人。
    #[must_use]
    pub fn people(&self) -> &[Person] {
        &self.people
    }

    /// 有几个人。
    #[must_use]
    pub fn len(&self) -> usize {
        self.people.len()
    }

    /// 是不是空的。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.people.is_empty()
    }

    /// 和每个人比余弦相似度，交回最像的和第二像的；花名册是空的交回 `None`。
    pub(crate) fn rank(&self, voice: &[f32]) -> Option<Ranking> {
        let scores: Vec<f32> = self
            .people
            .iter()
            .map(|person| cosine(&person.voice, voice))
            .collect();
        // 相似度一样时取先进花名册的那个人。
        let (best, score) = scores.iter().copied().enumerate().fold(
            None,
            |top: Option<(usize, f32)>, (index, score)| match top {
                Some((_, high)) if score <= high => top,
                _ => Some((index, score)),
            },
        )?;
        let runner_up = scores
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != best)
            .map(|(_, score)| *score)
            .reduce(f32::max);
        Some(Ranking {
            best,
            score,
            runner_up,
        })
    }
}

/// 两个向量的余弦相似度；长度对不上、有一个全是零的交回 0。
#[must_use]
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm =
        a.iter().map(|x| x * x).sum::<f32>().sqrt() * b.iter().map(|y| y * y).sum::<f32>().sqrt();
    if norm > 0.0 && norm.is_finite() {
        dot / norm
    } else {
        0.0
    }
}

/// 化成长度为 1 的向量；空的、全是零的、有非数的交回 `None`。
fn unit(voice: &[f32]) -> Option<Vec<f32>> {
    let norm = voice.iter().map(|x| x * x).sum::<f32>().sqrt();
    (norm > 0.0 && norm.is_finite()).then(|| voice.iter().map(|x| x / norm).collect())
}

#[expect(clippy::cast_precision_loss, reason = "次数最多 32")]
fn f32_from(n: u32) -> f32 {
    n as f32
}

#[cfg(test)]
mod tests;
