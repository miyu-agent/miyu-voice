//! 收麦的线程（施工 LV-55）：一直收着麦（让给听写、过回声消除都在 [`crate::capture`]），每一帧先过唤醒词那一道门，再交给引擎。
//!
//! 门开着（一直在听、场景开着，或者叫唤醒词才听时对话开着）交原样的声音；关着交同样长的静音，引擎听不到、不认字、不记。她
//! 说话时麦克风里主要是她自己的声音（回声没消干净，[`crate::echo`]）的那几帧也交静音，免得引擎把她自己的声音当成有人开口。

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::Service;
use crate::capture;
use crate::cues::Moment;
use crate::ears::{self, Ears, Tuning};
use crate::listen::{Event, Listener};
use crate::models::Models;
use crate::notify::Notice;

/// 喊了唤醒词以后等下一句多久（只说了唤醒词的）：这么久还没开口就不等了，开了口的等这一句说完。
pub const AWAIT: Duration = Duration::from_secs(8);
/// `miyu listen` 开了对话以后等多久：同她答完以后的追问窗口。
pub const AWAIT_COMMAND: Duration = crate::window::FOLLOW_UP;

/// 另开线程一直收麦，到程序退出。
pub fn run(service: &Arc<Service>, models: Models) {
    let service = Arc::clone(service);
    std::thread::spawn(move || {
        // 唤醒词那一套（两个模型，约 40 MB）第一次真的开麦收到声音时才建。
        let mut ears = Ears::<Listener>::default();
        let mut gate = Gate::default();
        let device = || Some(service.settings().microphone).filter(|name| !name.is_empty());
        let say = |notice| service.notifier.show(notice);
        capture::run(
            &device,
            &service.switches,
            service.host.mic(),
            &say,
            |frame| {
                let tuning = Tuning::of(&service.settings());
                let Some(listener) = ears.tuned(&tuning, |tuning| ears::build(&models, tuning))
                else {
                    // 唤醒词建不成的：一直在听的照样交给引擎。
                    if service.always() {
                        service.host.feed(frame.to_vec());
                    }
                    return;
                };
                gate.frame(&service, listener, frame);
            },
        );
    });
}

/// 门：叫醒以后等下一句的那一段、上一帧对话开没开。
#[derive(Default)]
struct Gate {
    awaiting: Option<(Instant, Duration)>,
    was_open: bool,
}

impl Gate {
    /// 从 `now` 起等下一句，最多等 `wait`。
    fn wait(&mut self, now: Instant, wait: Duration) {
        self.awaiting = Some((now, wait));
    }

    /// 到 `now` 还等不等：等够了、这时没有人在说话的不等了。
    fn still_waits(&mut self, now: Instant, hearing: bool) -> bool {
        let over = |(since, wait): &mut (Instant, Duration)| now.duration_since(*since) > *wait;
        self.awaiting.take_if(|one| over(one) && !hearing);
        self.awaiting.is_some()
    }

    fn frame(&mut self, service: &Service, listener: &mut Listener, frame: &[f32]) {
        let switches = &service.switches;
        if switches.wake.swap(false, Ordering::SeqCst) {
            self.wait(Instant::now(), AWAIT_COMMAND);
        }
        if switches.ended.swap(false, Ordering::SeqCst) {
            self.awaiting = None;
        }
        let waits = self.still_waits(Instant::now(), listener.hearing());
        service.apply_listening();
        let always = service.always();
        // 对话：叫醒以后等下一句、她在想在说、念完以后的追问窗口（一直在听时没有「对话」这回事，门一直开）。
        let open = !always && (waits || service.window_open());
        switches.open.store(open, Ordering::SeqCst);
        listener.set_window(open);
        if self.was_open && !open {
            if !switches.silenced.swap(false, Ordering::SeqCst) {
                service.cue(Moment::Ended);
                service.notifier.show(Notice::ConversationOff);
            }
            service.address(false);
            service.session_between_conversations();
        }
        self.was_open = open;
        let echo =
            switches.speaking.load(Ordering::SeqCst) && switches.mostly_echo.load(Ordering::SeqCst);
        service.host.feed(let_in(always || open, echo, frame));
        for event in listener.feed(frame) {
            match event {
                Event::Wake { rest, .. } => {
                    service.address(true);
                    if always {
                        continue;
                    }
                    if let Some(core) = service.core.get() {
                        service.woken(core);
                    }
                    service.notifier.show(Notice::Listening);
                    self.wait(Instant::now(), AWAIT);
                    // 唤醒词后面紧跟着说的：那时门还关着，引擎没听到，补交。
                    if !rest.is_empty() {
                        service.host.feed(rest);
                    }
                }
                // 窗口开着时说的一句：窗口再留一会儿（认字、交给她这段不关）。
                Event::Speech(_) => self.wait(Instant::now(), AWAIT),
                // 对话里有人开口了：再交一次「对它说」开（按一次只算到紧接着的那一句）。她正在说的时候不交，停不停由引擎照人声定。
                Event::Onset => {
                    if open && !switches.speaking.load(Ordering::SeqCst) {
                        service.address(true);
                    }
                }
            }
        }
    }
}

/// 交给引擎的一帧：门关着、主要是她自己的声音的，换成同样长的静音（不是不交，引擎的钟照声音走）。
fn let_in(open: bool, echo: bool, frame: &[f32]) -> Vec<f32> {
    if open && !echo {
        frame.to_vec()
    } else {
        vec![0.0; frame.len()]
    }
}

#[cfg(test)]
mod tests;
