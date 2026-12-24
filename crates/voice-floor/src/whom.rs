//! 「对谁说」：收事件，给每一句话判一次。规则的先后见库的文档。

use std::collections::VecDeque;

use crate::sound::{Syllable, closeness, syllables};
use crate::{
    Basis, Config, ID_MAX, Input, POST_SYLLABLES, Post, Reply, SPOKEN_SYLLABLES, To, Utterance,
    Verdict,
};

/// 判断一句话是对谁说的。按发生的先后把事件交给 [`Whom::feed`]。
///
/// 留着的东西都有时间和条数两个上限：文字最多留 [`Config::post_window`]、[`Config::posts_max`] 条；说过的话（只留说话人、
/// 结束时间、把握、叫没叫名字，不留文字）最多留 [`Config::lone`] 和 [`Config::alternation`] 里长的那个、
/// [`Config::turns_max`] 句；AI 说完的那一段只留最近的一段。
#[derive(Debug, Clone)]
pub struct Whom {
    config: Config,
    /// 见过的最晚的时间。
    now: u64,
    /// 「对它说」开着时，从什么时候起算没人说话（打开的时间，或者开着时最后一句话结束的时间）；关着是 `None`。
    address: Option<u64>,
    /// AI 最近说完的那一段。
    reply: Option<Reply>,
    /// 最近的文字，先来的在前。
    posts: VecDeque<Kept>,
    /// 最近说过的话，先说的在前。
    turns: VecDeque<Turn>,
}

/// 留着的一条文字：只留编号、谁发的、时间和音节。
#[derive(Debug, Clone)]
struct Kept {
    id: String,
    from: String,
    at: u64,
    syllables: Vec<Syllable>,
}

/// 留着的一句话。
#[derive(Debug, Clone)]
struct Turn {
    speaker: String,
    confident: bool,
    end: u64,
    named: bool,
}

impl Whom {
    /// 照 `config` 建。
    #[must_use]
    pub fn new(config: Config) -> Whom {
        Whom {
            config,
            now: 0,
            address: None,
            reply: None,
            posts: VecDeque::new(),
            turns: VecDeque::new(),
        }
    }

    /// 配置。
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// 交一个事件。交的是「说了一句」时交回对它的判断，别的事件交回 `None`。
    pub fn feed(&mut self, input: Input) -> Option<Verdict> {
        match input {
            Input::Utterance(utterance) => Some(self.utterance(&utterance)),
            Input::Post(post) => {
                self.post(&post);
                None
            }
            Input::Reply(reply) => {
                self.clock(reply.at);
                self.reply = Some(Reply {
                    to: reply.to.as_deref().map(clip),
                    ..reply
                });
                None
            }
            Input::Address { on, at } => {
                self.clock(at);
                self.address = on.then_some(at);
                None
            }
        }
    }

    /// 在 `at` 这个时候，「对它说」的开关算不算开着（开着，并且没有超过 [`Config::address_idle`] 没人说话）。
    #[must_use]
    pub fn addressing(&self, at: u64) -> bool {
        self.address
            .is_some_and(|since| at.saturating_sub(since) < self.config.address_idle)
    }

    /// 到 `at` 为止的最近 [`Config::lone`] 里，有没有听到过第二个人的声音（不管把握够不够，按说话人的编号数）。
    /// 场控以后用它在主动和保守之间切换。
    #[must_use]
    pub fn second_voice(&self, at: u64) -> bool {
        self.voices(at) >= 2
    }

    /// 换了会话（施工 LV-11）：和会话有关的短期状态忘掉：最近的文字、AI 刚说完的那一段（接话的窗口）、「对它说」的开关。
    /// 说过的话（谁在什么时候说过，「最近有没有第二个人声」「交替说话」看它）是房间里的事，照旧。
    pub fn switch(&mut self) {
        self.address = None;
        self.reply = None;
        self.posts.clear();
    }

    /// 「让它停」（施工 LV-69）：忘掉 AI 刚说完的那一段。人刚让它停，接着说的多半是对别人说的，不算接它的话；叫名字、打开
    /// 「对它说」照旧。
    pub fn hush(&mut self) {
        self.reply = None;
    }

    /// 现在留着多少条文字。
    #[must_use]
    pub fn held_posts(&self) -> usize {
        self.posts.len()
    }

    /// 现在留着多少句话。
    #[must_use]
    pub fn held_turns(&self) -> usize {
        self.turns.len()
    }

    /// 一句话：先看开关是不是该自动关了，把这句话记下来，再从上到下套规则，命中就停。
    fn utterance(&mut self, utterance: &Utterance) -> Verdict {
        let now = utterance.end.max(utterance.start);
        self.clock(now);
        let speaker = clip(&utterance.speaker);
        let address = match self.address {
            Some(since) if utterance.start.saturating_sub(since) < self.config.address_idle => {
                self.address = Some(since.max(now));
                true
            }
            _ => {
                self.address = None;
                false
            }
        };
        self.remember(Turn {
            speaker: speaker.clone(),
            confident: utterance.confident,
            end: now,
            named: utterance.named,
        });
        let spoken = utterance
            .text
            .as_deref()
            .map(|text| syllables(text, SPOKEN_SYLLABLES));
        address
            .then_some(Verdict {
                to: To::Ai,
                basis: Basis::Address,
            })
            .or_else(|| {
                utterance.named.then_some(Verdict {
                    to: To::Ai,
                    basis: Basis::Name,
                })
            })
            .or_else(|| self.replied(utterance, &speaker, now))
            .or_else(|| self.resembles(spoken.as_deref(), now))
            .or_else(|| self.alternates(now))
            .unwrap_or(Verdict {
                to: To::Unsure,
                basis: Basis::Nothing,
            })
    }

    /// 第 3 条：AI 刚对这个人说完，这个人接话。
    fn replied(&self, utterance: &Utterance, speaker: &str, now: u64) -> Option<Verdict> {
        let reply = self.reply.as_ref()?;
        // 把握不够的不知道是不是那个人；整句都在 AI 说完以前的不是接它的话。
        if !utterance.confident || utterance.end < reply.at {
            return None;
        }
        let limit = if reply.question {
            self.config.reply_question
        } else {
            self.config.reply
        };
        if utterance.start.saturating_sub(reply.at) > limit {
            return None;
        }
        let lone = match &reply.to {
            Some(to) if to == speaker => false,
            None if self.voices(now) == 1 => true,
            _ => return None,
        };
        Some(Verdict {
            to: To::Ai,
            basis: Basis::Reply {
                question: reply.question,
                lone,
            },
        })
    }

    /// 第 4 条：和最近 [`Config::post_window`] 里的哪一条文字读音相近。多条相近时取最相近的，一样相近取最新的。
    fn resembles(&self, spoken: Option<&[Syllable]>, now: u64) -> Option<Verdict> {
        let spoken = spoken?;
        let mut best: Option<(f32, u64, &Kept)> = None;
        for post in &self.posts {
            if post.at > now || post.at.saturating_add(self.config.post_window) < now {
                continue;
            }
            let ratio = closeness(spoken, &post.syllables, self.config.short_post);
            if ratio < self.config.resemble {
                continue;
            }
            // 后来的排在后面：比得一样时用 `>=` 让后来的那条换上。
            if best.is_none_or(|(high, at, _)| (ratio, post.at) >= (high, at)) {
                best = Some((ratio, post.at, post));
            }
        }
        best.map(|(ratio, _, post)| Verdict {
            to: To::Post {
                id: post.id.clone(),
                from: post.from.clone(),
            },
            basis: Basis::Resemble { ratio },
        })
    }

    /// 第 5 条：从这一句往回数最近 [`Config::alternation`] 里的话，这个人和另一个人交替了几段。同一个人连着说的算一段；
    /// 把握不够的话跳过；碰到叫了名字的话、第三个人就停。
    fn alternates(&self, now: u64) -> Option<Verdict> {
        let current = self.turns.back()?;
        if !current.confident {
            return None;
        }
        let since = now.saturating_sub(self.config.alternation);
        let mut turns = 0;
        let mut other: Option<&str> = None;
        let mut last: Option<&str> = None;
        for turn in self.turns.iter().rev() {
            if turn.end < since {
                break;
            }
            if !turn.confident {
                continue;
            }
            if turn.named {
                break;
            }
            let speaker = turn.speaker.as_str();
            if last == Some(speaker) {
                continue;
            }
            if speaker != current.speaker {
                match other {
                    None => other = Some(speaker),
                    Some(known) if known != speaker => break,
                    Some(_) => {}
                }
            }
            turns += 1;
            last = Some(speaker);
        }
        let with = other?;
        (turns >= self.config.rounds.saturating_mul(2)).then(|| Verdict {
            to: To::Other,
            basis: Basis::Alternation {
                with: with.to_string(),
                turns,
            },
        })
    }

    /// 最近 [`Config::lone`] 里听到过几个人（按说话人的编号数）。
    fn voices(&self, at: u64) -> usize {
        let since = at.saturating_sub(self.config.lone);
        let mut seen: Vec<&str> = Vec::new();
        for turn in self.turns.iter().filter(|turn| turn.end >= since) {
            if !seen.contains(&turn.speaker.as_str()) {
                seen.push(&turn.speaker);
            }
        }
        seen.len()
    }

    /// 记下一条文字（只留音节）。
    fn post(&mut self, post: &Post) {
        self.clock(post.at);
        while self.posts.len() >= self.config.posts_max.max(1) {
            self.posts.pop_front();
        }
        self.posts.push_back(Kept {
            id: clip(&post.id),
            from: clip(&post.from),
            at: post.at,
            syllables: syllables(&post.text, POST_SYLLABLES),
        });
    }

    /// 记下一句话。
    fn remember(&mut self, turn: Turn) {
        while self.turns.len() >= self.config.turns_max.max(1) {
            self.turns.pop_front();
        }
        self.turns.push_back(turn);
    }

    /// 时间往前走到 `at`（往回的不算），丢掉过了时限的文字和话。
    fn clock(&mut self, at: u64) {
        self.now = self.now.max(at);
        let now = self.now;
        let post_window = self.config.post_window;
        while self
            .posts
            .front()
            .is_some_and(|post| post.at.saturating_add(post_window) < now)
        {
            self.posts.pop_front();
        }
        let keep = self.config.lone.max(self.config.alternation);
        while self
            .turns
            .front()
            .is_some_and(|turn| turn.end.saturating_add(keep) < now)
        {
            self.turns.pop_front();
        }
    }
}

/// 编号、名字最多留 [`ID_MAX`] 个字，按字符截。
fn clip(text: &str) -> String {
    text.chars().take(ID_MAX).collect()
}

#[cfg(test)]
mod tests;
