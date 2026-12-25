//! 施工 LV-69：一直在听、场景里按一下 `miyu listen`：AI 正在播、或者刚被人声停下 3 秒以内是让它停，别的时候打开「对它说」。
//! 引擎是真的（听、认字、合成、嘴都是假的，不出声），交给它的控制从宿主的记录里看。只在场景里按：场景外会响叫醒的那一声。

use std::sync::Arc;
use std::time::Duration;

use miyu_ext::{Core, FakeCore};
use serde_json::{Value, json};
use voice_engine::{
    Brain, Clip, Engine, EngineConfig, Entry, Heard, Line, Log, Mouth, Parts, Played, Recognizer,
    Synthesizer, Transcript,
};
use voice_hear::{Config, Embedder, Hearer, Roster, Vad};
use voice_turn::Outcome;

use super::super::Service;
use super::super::press::stopped_text;

/// 引擎要的几样都用它：听不见、认不出、合不成、不出声、不记。
struct Nothing;
impl Vad for Nothing {
    fn accept(&mut self, _samples: &[f32]) {}
    fn speaking(&self) -> bool {
        false
    }
}
impl Embedder for Nothing {
    fn embed(&mut self, _samples: &[f32]) -> Option<Vec<f32>> {
        None
    }
}
impl Recognizer for Nothing {
    fn transcribe(&mut self, _audio: &[f32]) -> Result<Transcript, String> {
        Err("deaf".to_string())
    }
}
impl Synthesizer for Nothing {
    fn synthesize(&mut self, _text: &str) -> Result<Clip, String> {
        Err("mute".to_string())
    }
}
impl Mouth for Nothing {
    fn play(&self, _clip: &Clip) -> Played {
        Played::Finished
    }
    fn stop(&self) {}
    fn position(&self) -> Option<u64> {
        None
    }
}
impl Brain for Nothing {
    fn record(&mut self, _line: &Line) -> u64 {
        1
    }
    fn open(
        &mut self,
        _round: u64,
        _items: &[u64],
        _owner: bool,
        _names: &[String],
        _unheard: &[u64],
    ) -> bool {
        true
    }
    fn interrupt(&mut self, _round: u64) {}
    fn join(&mut self, _round: u64, _id: u64) -> bool {
        false
    }
    fn settle(&mut self, _id: u64, _outcome: Outcome) {}
    fn cut(&mut self, _round: u64, _heard: Option<&Heard>, _unsaid: &[String]) {}
    fn owners(&self) -> Option<Vec<String>> {
        None
    }
}
impl Log for Nothing {
    fn record(&mut self, _entry: &Entry) {}
}

struct Rig {
    service: Arc<Service>,
    core: FakeCore,
    client: Core,
    _engine: Engine,
}

/// 场景开着、引擎起来了的助手。
fn in_scene() -> Rig {
    let (service, core, client) = super::assistant();
    service.host.pretend_scene(Some("s1"));
    let engine = Engine::start(Parts {
        hearer: Hearer::new(Nothing, Nothing, Config::default(), Roster::new()),
        recognizer: Box::new(Nothing),
        brain: Box::new(Nothing),
        synthesizer: Box::new(Nothing),
        mouth: Arc::new(Nothing),
        log: Box::new(Nothing),
        speakable: Box::new(|text: &str| Some(text.to_string())),
        config: EngineConfig::default(),
    })
    .unwrap();
    service.host.pretend_engine(engine.handle());
    Rig {
        service,
        core,
        client,
        _engine: engine,
    }
}

impl Rig {
    fn listen(&self, params: &Value) -> Value {
        self.service.switch(params, &self.client).unwrap()
    }

    fn toggle(&self) -> Value {
        self.listen(&json!({"to": "toggle"}))
    }

    /// 交给引擎的控制，照先后。
    fn controls(&self) -> Vec<String> {
        let status = self
            .core
            .request("method.call", json!({"method": "status"}));
        status["recent"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|line| serde_json::from_str::<Value>(line.as_str()?).ok())
            .filter(|line| line["kind"] == "control")
            .filter_map(|line| line["control"].as_str().map(str::to_string))
            .collect()
    }

    fn saying(&self) {
        self.service
            .staged(&json!({"kind": "saying", "round": 1, "id": 1, "text": "好的。"}));
    }

    fn said(&self, outcome: &str) {
        self.service
            .staged(&json!({"kind": "said", "round": 1, "id": 1, "outcome": outcome}));
    }

    /// 被人声停下、留着，已经过了 `ago`。
    fn held(&self, ago: Duration) {
        self.saying();
        self.said("held");
        self.service.press.held_before(ago);
    }
}

fn stopped() -> Value {
    json!({"stopped": true, "listening": false, "text": "stopped"})
}

#[test]
fn a_press_while_the_ai_is_speaking_makes_it_stop() {
    let rig = in_scene();
    rig.saying();
    assert_eq!(rig.toggle(), stopped());
    assert_eq!(rig.controls(), ["Stop"], "没有打开「对它说」");

    // 没写 `to` 的一样。
    let rig = in_scene();
    rig.saying();
    assert_eq!(rig.listen(&json!({})), stopped());
    assert_eq!(rig.controls(), ["Stop"]);
}

#[test]
fn a_press_within_3_seconds_after_a_voice_stopped_the_ai_makes_it_stop() {
    let rig = in_scene();
    rig.held(Duration::from_secs(1));
    assert_eq!(rig.toggle(), stopped());
    assert_eq!(rig.controls(), ["Stop"]);
    // 停过了：再按一下是打开「对它说」。
    assert_eq!(rig.toggle(), json!({"listening": true}));
    assert_eq!(rig.controls(), ["Stop", "Talk(true)"]);
}

#[test]
fn a_press_at_any_other_time_opens_the_address_switch() {
    let opened = |rig: &Rig, why: &str| {
        assert_eq!(rig.toggle(), json!({"listening": true}), "{why}");
        assert_eq!(rig.controls(), ["Talk(true)"], "{why}");
    };
    let rig = in_scene();
    rig.held(Duration::from_secs(4));
    opened(&rig, "被停下 4 秒以后");

    let rig = in_scene();
    rig.saying();
    rig.said("finished");
    super::round(&rig.service, "ended");
    opened(&rig, "自己说完了");

    // 施工 LV-76：还在写、一个字都没出声的不算在说。
    let rig = in_scene();
    super::round(&rig.service, "started");
    opened(&rig, "还没出声");

    let rig = in_scene();
    opened(&rig, "从来没说过话");

    // 被停下以后别处让它停过了（命令、说出来的）：没有要停的了。
    let rig = in_scene();
    rig.held(Duration::from_secs(1));
    rig.service.host.hush().unwrap();
    super::round(&rig.service, "interrupted");
    assert_eq!(rig.toggle(), json!({"listening": true}));
    assert_eq!(rig.controls(), ["Stop", "Talk(true)"]);
}

/// 施工 LV-76：一轮开了口、还没说完，正好在两句之间的空隙里（下一句还在合成）按：也是让它停。
#[test]
fn a_press_between_two_sentences_makes_it_stop() {
    let rig = in_scene();
    super::round(&rig.service, "started");
    rig.saying();
    rig.said("finished");
    assert_eq!(rig.toggle(), stopped());
    assert_eq!(rig.controls(), ["Stop"]);
    // 停过了：再按一下是打开「对它说」。
    assert_eq!(rig.toggle(), json!({"listening": true}));

    // 别的轮到头了不碍这一轮。
    let rig = in_scene();
    rig.saying();
    rig.said("finished");
    rig.service
        .staged(&json!({"kind": "round", "round": 7, "state": "interrupted"}));
    assert_eq!(rig.toggle(), stopped());
}

/// 施工 LV-76：主播开口停下它、他说的话认出来了，旧的那一轮跟着作废，听过以后正要再开一轮：3 秒以内按还是让它停。
#[test]
fn a_press_right_after_the_old_round_was_dropped_still_makes_it_stop() {
    let rig = in_scene();
    rig.held(Duration::from_secs(2));
    super::round(&rig.service, "interrupted");
    super::round(&rig.service, "started");
    assert_eq!(rig.toggle(), stopped());
    assert_eq!(rig.controls(), ["Stop"]);
}

#[test]
fn stopping_also_closes_the_address_switch_when_it_was_open() {
    let rig = in_scene();
    rig.toggle();
    rig.saying();
    assert_eq!(rig.toggle(), stopped());
    assert_eq!(rig.controls(), ["Talk(true)", "Stop", "Talk(false)"]);
}

/// `on` 永远是打开「对它说」，AI 正在说也一样。
#[test]
fn on_still_opens_the_address_switch_while_the_ai_is_speaking() {
    let rig = in_scene();
    rig.saying();
    assert_eq!(rig.listen(&json!({"to": "on"})), json!({"listening": true}));
    assert_eq!(rig.controls(), ["Talk(true)"]);
}

#[test]
fn the_line_the_command_prints_is_in_three_languages() {
    assert_eq!(stopped_text("zh"), "已停下");
    assert_eq!(stopped_text("ja"), "停止しました");
    assert_eq!(stopped_text("en"), "stopped");
    assert_eq!(stopped_text("fr"), "stopped");
}
