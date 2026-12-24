//! 播这一头：场控说播、停、停下但留着（施工 LV-47）、打断、没说出来时照做；嘴报的事件交回场控；算「听到了哪里」。

use voice_floor::{Event, Input, Reached, Reply};

use std::collections::VecDeque;

use super::{Heart, Job, push_capped};
use crate::{Clip, Entry, GIVEN_MAX, Heard, Lost, STOPPED_MAX, Spoken, Stale};

/// 交给了场控的一句。
pub(super) struct Given {
    pub(super) id: u64,
    pub(super) round: u64,
    /// 头脑写的原文。
    pub(super) text: String,
    /// 念的文字。
    pub(super) said: String,
    pub(super) duration: u64,
    /// 还没交给嘴的声音。
    pub(super) clip: Option<Clip>,
    /// 交给嘴的那一份的拷贝（施工 LV-47）：被人声打断、停下但留着时放回 `clip`，接着说时不用重新合成；播完、作废时丢掉。
    pub(super) spare: Option<Clip>,
    pub(super) fate: Fate,
    /// 带了禁词（施工 LV-14）：场控说播时不播，报「停了、播了 0 毫秒」。
    pub(super) withheld: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fate {
    /// 排在场控里。
    Queued,
    /// 交给嘴了。
    Playing,
    /// 完整播完了。
    Done,
    /// 停了、过期了、没说出来（已经告诉过头脑）。
    Gone,
}

impl Heart {
    /// 场控说播这一句：把它的声音交给嘴的线程。
    pub(super) fn play(&mut self, id: u64) {
        // 带了禁词的一句（施工 LV-14）：不交给嘴、不记「开始播了」，告诉场控停了、播了 0 毫秒；字留着，这一轮结束或者被打断时
        // 和别的没说出来的合成一条告诉头脑。
        if let Some(given) = self
            .given
            .iter_mut()
            .find(|given| given.id == id && given.withheld)
        {
            given.fate = Fate::Gone;
            let kept = (given.round, id, given.text.clone());
            push_capped(&mut self.withheld, kept, GIVEN_MAX);
            self.later.push_back(Event::PlayStopped { id, played: 0 });
            return;
        }
        let clip = self
            .given
            .iter_mut()
            .find(|given| given.id == id)
            .and_then(|given| {
                given.fate = Fate::Playing;
                given.spare.clone_from(&given.clip);
                given.clip.take()
            });
        let Some(clip) = clip else {
            // 记着的句子被挤掉了：告诉场控这一句停了，不让它等。
            self.lost(Lost::Sentence, 1);
            self.later.push_back(Event::PlayStopped { id, played: 0 });
            return;
        };
        self.playing = Some(id);
        self.jobs.push(Job::Play {
            id,
            clip,
            stops: self.stops,
        });
    }

    /// 场控说停下：先问嘴播到了多少毫秒，再停，把这个数交给场控。
    pub(super) fn stop(&mut self) {
        let position = self.mouth.position();
        self.mouth.stop();
        self.stops += 1;
        if let Some(id) = self.playing.take() {
            self.said(id, false);
            push_capped(&mut self.stopped, id, STOPPED_MAX);
            self.cut_at = Some((id, position));
            if let Some(given) = self.given.iter_mut().find(|given| given.id == id) {
                given.fate = Fate::Gone;
                given.spare = None;
            }
            self.later.push_back(Event::PlayStopped {
                id,
                played: position.unwrap_or(0),
            });
        }
    }

    /// 场控说停下这一句、但留着（施工 LV-47）：停嘴（照「停下」加一次「停过」，排着没开始播的那一段不播），这一句回到「排在
    /// 场控里」，声音放回去；字幕记一笔「留着」（之后同一句会再记一次开始播）。被停的那次播放晚到的报告记下来丢掉。不告诉场控
    /// 停了（场控自己已经收拾好），不告诉头脑。
    pub(super) fn hold(&mut self, id: u64) {
        self.mouth.stop();
        self.stops += 1;
        if self.playing.take_if(|playing| *playing == id).is_some() {
            push_capped(&mut self.ghosts, id, STOPPED_MAX);
        }
        let Some(given) = self.given.iter_mut().find(|given| given.id == id) else {
            return;
        };
        given.fate = Fate::Queued;
        if given.clip.is_none() {
            given.clip = given.spare.take();
        }
        let round = given.round;
        if self.announced == Some(id) {
            self.announced = None;
            self.log.record(&Entry::Held { round, id });
        }
    }

    /// 场控说打断这一轮：告诉头脑听到了哪里；排在场控里的、还在流水线上的告诉头脑没说出来，合成的那一头丢掉这一轮。停下、放
    /// 回去的那一句（施工 LV-76）算在听到了哪里，不算没说出来，和正在播时停掉的一样。
    pub(super) fn interrupted(&mut self, round: u64, reached: &Reached) {
        let done = reached
            .done
            .iter()
            .filter_map(|id| self.given.iter().find(|given| given.id == *id))
            .map(|given| given.text.clone())
            .collect();
        let cut = reached.cut.and_then(|(id, estimate)| {
            let played = match self.cut_at {
                Some((stopped, Some(position))) if stopped == id => position,
                _ => estimate,
            };
            let given = self.given.iter().find(|given| given.id == id)?;
            reached_text(&given.text, played, given.duration)
        });
        self.cut_at = None;
        let capped = self.capping(round);
        let stopped = match self.stopping.iter().position(|of| *of == round) {
            Some(index) => self.stopping.remove(index).is_some(),
            None => false,
        };
        if capped.is_some() || stopped {
            // 说够了（施工 LV-23）、头脑叫停的（施工 LV-51，人从外面打断了那一轮）、还没播就收回的（施工 LV-70）：没有人声打断
            // 它说的话，不报听到了哪里。
            self.brain.cancel(round);
        } else {
            self.brain.interrupt(round, &Heard { done, cut });
        }
        let held = reached.cut.map(|(id, _)| id);
        let mut unsaid = Vec::new();
        for given in &mut self.given {
            if given.round == round && given.fate == Fate::Queued {
                given.fate = Fate::Gone;
                given.clip = None;
                given.spare = None;
                if held != Some(given.id) {
                    unsaid.push((given.id, given.text.clone()));
                }
            }
        }
        if let Some(index) = self
            .speeches
            .iter()
            .position(|speech| speech.round == round)
        {
            let speech = self.speeches.remove(index);
            unsaid.extend(self.drain(speech));
        }
        if let Some(spoken) = capped {
            let dropped = unsaid.len();
            self.log.record(&Entry::Capped {
                round,
                spoken,
                dropped,
            });
        }
        self.unsaid_merged(round, unsaid);
    }

    /// 告诉头脑这一轮这几句没说出来：并上这一轮被禁词拿掉的（施工 LV-14），照句子原来的先后合成一条；没有就不说。
    pub(super) fn unsaid_merged(&mut self, round: u64, mut items: Vec<(u64, String)>) {
        let mut kept = VecDeque::new();
        for (of, id, text) in std::mem::take(&mut self.withheld) {
            if of == round {
                items.push((id, text));
            } else {
                kept.push_back((of, id, text));
            }
        }
        self.withheld = kept;
        items.sort_by_key(|(id, _)| *id);
        if !items.is_empty() {
            let texts: Vec<String> = items.into_iter().map(|(_, text)| text).collect();
            self.brain.unsaid(round, &texts);
        }
    }

    /// 场控说这几句没说出来：照轮告诉头脑。
    pub(super) fn unsaid_ids(&mut self, ids: &[u64]) {
        let mut rounds: Vec<(u64, Vec<(u64, String)>)> = Vec::new();
        for id in ids {
            let Some(given) = self
                .given
                .iter_mut()
                .find(|given| given.id == *id && given.fate != Fate::Gone)
            else {
                continue;
            };
            given.fate = Fate::Gone;
            given.clip = None;
            given.spare = None;
            let item = (given.id, given.text.clone());
            match rounds.iter_mut().find(|(round, _)| *round == given.round) {
                Some((_, texts)) => texts.push(item),
                None => rounds.push((given.round, vec![item])),
            }
        }
        for (round, texts) in rounds {
            self.unsaid_merged(round, texts);
        }
    }

    /// 嘴的事件：不是正在播的那一句的（停下了的、晚到的）记一笔丢掉。
    pub(super) fn spoken(&mut self, spoken: Spoken) {
        let id = match &spoken {
            Spoken::Started { id }
            | Spoken::Ended { id }
            | Spoken::Stopped { id }
            | Spoken::Failed { id, .. } => *id,
        };
        // 停下但留着的那一次播放的结果（施工 LV-47）：嘴一次播放只报一个结果，照先后在重播以前到，认出来丢掉。
        if !matches!(spoken, Spoken::Started { .. })
            && let Some(index) = self.ghosts.iter().position(|ghost| *ghost == id)
        {
            self.ghosts.remove(index);
            self.log.record(&Entry::Stale { what: Stale::Mouth });
            return;
        }
        if self.playing != Some(id) {
            self.log.record(&Entry::Stale { what: Stale::Mouth });
            return;
        }
        match spoken {
            Spoken::Started { .. } => {
                self.saying(id);
                self.feed_floor(Event::PlayStarted { id });
            }
            Spoken::Ended { .. } => {
                self.said(id, true);
                self.playing = None;
                self.finished(id);
                self.feed_floor(Event::PlayEnded { id });
            }
            Spoken::Stopped { .. } | Spoken::Failed { .. } => {
                // 不是场控叫停的：这一句没播完，告诉头脑没说出来。
                self.said(id, false);
                self.playing = None;
                if let Spoken::Failed { error, .. } = spoken {
                    self.log.record(&Entry::PlayFailed { id, error });
                }
                self.unsaid_ids(&[id]);
                self.feed_floor(Event::PlayStopped { id, played: 0 });
            }
        }
    }

    /// 嘴说这一句开始播了：记一笔（施工 LV-9：字幕用，带文字和时长；施工 LV-12 起字幕用头脑写的原文，不是念的文字）。
    fn saying(&mut self, id: u64) {
        let Some(given) = self.given.iter().find(|given| given.id == id) else {
            return;
        };
        self.log.record(&Entry::Saying {
            round: given.round,
            id,
            text: given.text.clone(),
            duration: given.duration,
        });
        self.announced = Some(id);
    }

    /// 记过「开始播了」的那一句播完了（`finished`）或者停了、出错了：记一笔。没记过开始的不记。
    fn said(&mut self, id: u64, finished: bool) {
        if self.announced != Some(id) {
            return;
        }
        self.announced = None;
        let round = self
            .given
            .iter()
            .find(|given| given.id == id)
            .map_or(0, |given| given.round);
        self.log.record(&Entry::Said {
            round,
            id,
            finished,
        });
    }

    /// 一句完整播完了：告诉「对谁说」AI 刚对谁说完（以问句结尾的接话时限长一些）。
    fn finished(&mut self, id: u64) {
        let Some(given) = self.given.iter_mut().find(|given| given.id == id) else {
            return;
        };
        given.fate = Fate::Done;
        given.spare = None;
        let question = given.said.trim_end().ends_with(['?', '？']);
        let round = given.round;
        let to = self
            .speeches
            .iter()
            .find(|speech| speech.round == round)
            .and_then(|speech| speech.to.clone());
        self.whom.feed(Input::Reply(Reply {
            to,
            at: self.now,
            question,
        }));
    }
}

/// 被停的那一句大约播到的地方：按播了的毫秒数占时长的比例，按字符取前面那一截。一个字都没播到的是 `None`。
pub(crate) fn reached_text(text: &str, played: u64, duration: u64) -> Option<String> {
    if duration == 0 {
        return None;
    }
    let chars = text.chars().count();
    let whole = u128::from(u64::try_from(chars).unwrap_or(u64::MAX));
    let part = whole * u128::from(played.min(duration)) / u128::from(duration);
    let take = usize::try_from(part).unwrap_or(chars);
    let prefix: String = text.chars().take(take).collect();
    let prefix = prefix.trim_end();
    (!prefix.is_empty()).then(|| prefix.to_string())
}
