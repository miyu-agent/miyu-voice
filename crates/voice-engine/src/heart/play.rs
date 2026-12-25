//! 播这一头：念、停、作废时照做；嘴报的事报给「什么时候说」；记念到了哪里、哪几句没念，告诉头脑。

use voice_turn::{Event, Step};

use super::{Heart, Job};
use crate::{Clip, Entry, GIVEN_MAX, Heard, Lost, Spoken, Stale};

/// 报过「写好了」的一句。
pub(super) struct Given {
    pub(super) round: u64,
    pub(super) id: u64,
    /// 头脑写的原文。
    text: String,
    duration: u64,
    /// 声音：可能还要念（停下以后要从头再念一次），念完了、作废了的没有。
    pub(super) clip: Option<Clip>,
    /// 完整念完了。
    done: bool,
    /// 停下的时候播了多少毫秒，停过两次的取长的。
    played: u64,
}

impl Given {
    pub(super) fn new(round: u64, id: u64, text: String, clip: Option<Clip>) -> Given {
        Given {
            round,
            id,
            text,
            duration: clip.as_ref().map_or(0, |clip| clip.duration),
            clip,
            done: false,
            played: 0,
        }
    }

    /// 这一轮的，完整念完了。
    pub(super) fn is_read(&self, round: u64) -> bool {
        self.round == round && self.done
    }
}

/// 没念的一句。
pub(super) struct Unsaid {
    pub(super) round: u64,
    id: u64,
    text: String,
    /// 念不出来的：带了禁词、合成不出来、放不下。不然是有人说话、停下了才没念。
    pub(super) lost: bool,
}

impl Unsaid {
    pub(super) fn new(round: u64, id: u64, text: &str) -> Unsaid {
        Unsaid {
            round,
            id,
            text: text.to_string(),
            lost: false,
        }
    }

    pub(super) fn lost(round: u64, id: u64, text: &str) -> Unsaid {
        Unsaid {
            lost: true,
            ..Unsaid::new(round, id, text)
        }
    }
}

/// 交给嘴的一次播放。
pub(super) struct Playing {
    /// 第几次播放。
    play: u64,
    round: u64,
    line: u64,
    /// 嘴报开始播的时刻。
    since: Option<u64>,
    /// 到这时还没有报念完，就不等了。
    pub(super) late: u64,
}

impl Heart {
    fn line(&mut self, id: u64) -> Option<&mut Given> {
        self.given.iter_mut().find(|given| given.id == id)
    }

    /// 从头念这一句：把它的声音交给嘴的线程。
    pub(super) fn say(&mut self, round: u64, line: u64) {
        let Some(clip) = self.line(line).and_then(|given| given.clip.clone()) else {
            // 不会有；真有的话当念完了，不让它等。
            self.lost(Lost::Sentence, 1);
            return self.read(round, line);
        };
        self.plays += 1;
        self.playing = Some(Playing {
            play: self.plays,
            round,
            line,
            since: None,
            late: self.now + clip.duration + self.config.mouth_late,
        });
        self.jobs.push(Job::Play {
            id: self.plays,
            clip,
            stops: self.stops,
        });
    }

    fn read(&mut self, round: u64, line: u64) {
        let step = Step::Read { line };
        self.later.push_back(Event::Round { round, step });
    }

    /// 声音停下：先问嘴播到了多少毫秒，再停。
    pub(super) fn hush(&mut self) {
        let position = self.mouth.position();
        self.mouth.stop();
        self.stops += 1;
        let Some(Playing { line, since, .. }) = self.playing.take() else {
            return;
        };
        // 报过开始、嘴又说没有在播的，刚好播完。
        let played = position.unwrap_or_else(|| since.map_or(0, |since| self.now - since));
        if let Some(given) = self.line(line) {
            given.played = given.played.max(played);
        }
    }

    /// 说到一半没说完：记下念到了哪里。写好、还没念的跟着作废（[`Heart::sweep`]）。
    pub(super) fn cut(&mut self, round: u64, line: Option<u64>, stopped: bool) {
        if let Some(line) = line {
            self.mark(round, crate::RoundState::Interrupted);
            self.said(line, false);
        }
        let done = self.given.iter().filter(|given| given.is_read(round));
        let mut heard = Heard {
            done: done.map(|given| given.text.clone()).collect(),
            stopped,
            ..Heard::default()
        };
        // 快念完的那一句会念完，算念到了。
        let last = self.playing.as_ref().map(|playing| playing.line);
        if let Some(given) = line.and_then(|line| self.line(line)) {
            given.clip = None;
            heard.cut = reached_text(&given.text, given.played, given.duration);
            let reached = heard.cut.as_deref().unwrap_or_default();
            heard.rest = given.text[reached.len()..].trim_start().to_string();
        } else if let Some(given) = last.and_then(|line| self.line(line)) {
            let text = given.text.clone();
            heard.done.push(text);
        }
        self.reached = Some((round, heard));
        self.scrap();
    }

    /// 停下了、没有作废的那一句：之后可能从头再念。
    pub(super) fn held_back(&mut self) {
        if self.playing.is_none()
            && let Some((round, id)) = self.announced.take()
        {
            self.log.record(&Entry::Held { round, id });
        }
    }

    /// 写好、不会再念的几句记下没念；交回有没有。
    pub(super) fn drop_unread(&mut self) -> bool {
        let before = self.unsaid.len();
        for given in &mut self.given {
            let (round, id) = (given.round, given.id);
            if given.clip.is_some() && !self.turn.is_unread(round, id) {
                given.clip = None;
                self.unsaid.push(Unsaid::new(round, id, &given.text));
            }
        }
        self.unsaid.len() > before
    }

    /// 攒着的告诉头脑：念到了哪里，哪几句没念。照句子原来的先后，一轮一次。
    pub(super) fn tell(&mut self) {
        let mut reached = self.reached.take();
        let mut unsaid = std::mem::take(&mut self.unsaid);
        unsaid.sort_by_key(|one| (one.round, one.id));
        unsaid.drain(..unsaid.len().saturating_sub(GIVEN_MAX));
        for part in unsaid.chunk_by(|one, next| one.round == next.round) {
            let round = part[0].round;
            let heard = reached.take_if(|(of, _)| *of == round);
            let heard = heard.as_ref().map(|(_, heard)| heard);
            // 说到一半停下的，没念的几句都写在那一条里。
            let is_lost = |one: &&Unsaid| one.lost && heard.is_none();
            let (lost, unsaid): (Vec<&Unsaid>, _) = part.iter().partition(is_lost);
            let [unsaid, lost] = [unsaid, lost].map(|of| {
                let texts = of.into_iter().map(|one| one.text.clone());
                texts.collect::<Vec<_>>()
            });
            self.brain.cut(round, heard, &unsaid, &lost);
        }
        if let Some((round, heard)) = reached {
            self.brain.cut(round, Some(&heard), &[], &[]);
        }
    }

    /// 嘴的事：不是正在播的那一次的（停下了的、晚到的）记一笔丢掉。
    pub(super) fn spoken(&mut self, spoken: Spoken) {
        let id = match &spoken {
            Spoken::Started { id }
            | Spoken::Ended { id }
            | Spoken::Stopped { id }
            | Spoken::Failed { id, .. } => *id,
        };
        let Some(playing) = self.playing.as_mut().filter(|one| one.play == id) else {
            self.log.record(&Entry::Stale { what: Stale::Mouth });
            return;
        };
        let line = playing.line;
        match spoken {
            Spoken::Started { .. } => {
                playing.since = Some(self.now);
                let round = playing.round;
                let Some(given) = self.given.iter().find(|given| given.id == line) else {
                    return;
                };
                let left_ms = given.duration;
                playing.late = self.now + left_ms + self.config.mouth_late;
                self.log.record(&Entry::Saying {
                    round,
                    id: line,
                    text: given.text.clone(),
                    duration: left_ms,
                });
                self.announced = Some((round, line));
                let step = Step::Reading { line, left_ms };
                self.later.push_back(Event::Round { round, step });
            }
            Spoken::Ended { .. } => {
                if let Some(given) = self.line(line) {
                    (given.done, given.clip) = (true, None);
                }
                self.drafted.clear();
                self.over(true);
            }
            Spoken::Failed { error, .. } => self.play_failed(error),
            Spoken::Stopped { .. } => self.play_failed("stopped by the mouth itself".to_string()),
        }
    }

    /// 嘴一直不报念完：不等了。
    pub(super) fn mouth_late(&mut self) {
        if self
            .playing
            .as_ref()
            .is_some_and(|one| one.late <= self.now)
        {
            self.mouth.stop();
            self.stops += 1;
            self.play_failed("the mouth never reported the end".to_string());
        }
    }

    /// 没有播成：告诉头脑没念，照念完了往下走。
    fn play_failed(&mut self, error: String) {
        if let Some(line) = self.playing.as_ref().map(|playing| playing.line) {
            self.log.record(&Entry::PlayFailed { id: line, error });
            if let Some(given) = self.line(line) {
                given.clip = None;
                let text = Unsaid::lost(given.round, line, &given.text);
                self.unsaid.push(text);
            }
        }
        self.over(false);
    }

    /// 正在播的那一次到头了。
    fn over(&mut self, finished: bool) {
        if let Some(Playing { round, line, .. }) = self.playing.take() {
            self.said(line, finished);
            self.read(round, line);
        }
    }

    /// 记过「开始播了」的那一句播完了（`finished`）或者停了、出错了：记一笔。没记过开始的不记。
    fn said(&mut self, line: u64, finished: bool) {
        if let Some((round, id)) = self.announced.take_if(|(_, id)| *id == line) {
            self.log.record(&Entry::Said {
                round,
                id,
                finished,
            });
        }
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
