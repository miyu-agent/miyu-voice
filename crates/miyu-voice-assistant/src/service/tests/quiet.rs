//! 施工 LV-59 乙：场景里（直播）弹通知的那几条路（`hitched`、`watched`、`staged`、对话开关、收麦线程上的 `say`）一条都不弹；
//! 出了场景照旧弹。通知器是不往桌面上弹的那个（[`Notifier::recording`]），闸照真的装（[`Service::with_notifier`]）。
//!
//! 只在场景里调「开对话」：场景外调会真的响叫醒的那一声（测试不许出声）。结束对话那一声本来就不响（[`crate::cues::sound`]）。

use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use miyu_ext::{Core, CoreError, Extension, FakeCore};
use serde_json::{Map, json};

use super::super::Service;
use crate::host::Hitch;
use crate::notify::{Identity, Notice, Notifier, Step};

type Notices = Receiver<(Notice, String, Identity)>;

/// 起一个助手（不连真核心、不起引擎），通知记进交回的那一头；语音会话是 `s1`。
fn recorded() -> (Arc<Service>, FakeCore, Core, Notices) {
    let dir = std::env::temp_dir().join(format!("miyu-va-quiet-{}", std::process::id()));
    let (notifier, notices) = Notifier::recording();
    let service = Service::with_notifier(dir, None, notifier);
    let mut ext = Extension::new("t", "0");
    service.register(&mut ext);
    let (ready, client) = mpsc::channel::<Core>();
    let ready = Mutex::new(ready);
    ext.ready(move |core| {
        let _ = ready.lock().unwrap().send(core.clone());
    });
    let core = FakeCore::start(ext, Map::new());
    let client = client.recv_timeout(Duration::from_secs(10)).unwrap();
    service.host.pretend_session("s1");
    (service, core, client, notices)
}

fn refused(what: &str) -> CoreError {
    CoreError {
        code: Some(-32000),
        reason: Some("method_failed".to_string()),
        message: what.to_string(),
        data: json!({"reason": "method_failed", "message": what}),
    }
}

/// 弹通知的每一条路都走一遍：认字、合成、交给她出的岔子，没听清，这一轮模型出错，认成了什么、她答了什么，收麦出错，结束对话。
fn every_path(service: &Service, client: &Core) {
    service.switches.open.store(true, Ordering::SeqCst);
    service.hitched(Hitch::Recognition(refused(
        "The recording is digital silence: the microphone is muted.",
    )));
    service.hitched(Hitch::Speech(refused("no voice")));
    service.hitched(Hitch::Sending(refused("session gone")));
    service.hitched(Hitch::Unclear);
    service.watched("s1", &json!({"kind": "turn.started", "body": {}}));
    service.watched(
        "s1",
        &json!({"kind": "model.called", "body": {"error": {"message": "rate limited"}}}),
    );
    service.watched(
        "s1",
        &json!({"kind": "turn.ended", "body": {"reason": "error"}}),
    );
    service.staged(&json!({"kind": "heard", "to": "ai", "text": "你好"}));
    service.staged(&json!({"kind": "round", "round": 1, "state": "started"}));
    service.staged(&json!({"kind": "saying", "round": 1, "id": 1, "text": "在呢。"}));
    service.staged(&json!({"kind": "said", "round": 1, "id": 1, "outcome": "finished"}));
    service.staged(&json!({"kind": "round", "round": 1, "state": "ended"}));
    // 收麦的线程开不了麦时经 `say` 弹（`frames.rs`：`|notice| service.notifier.show(notice)`）。
    service.notifier.show(Notice::Trouble(
        Step::Microphone,
        "no microphone".to_string(),
    ));
    service.switches.open.store(true, Ordering::SeqCst);
    service.switch(&json!({"to": "off"}), client).unwrap();
}

fn drained(notices: &Notices) -> Vec<Notice> {
    notices.try_iter().map(|(notice, _, _)| notice).collect()
}

#[test]
fn nothing_pops_in_a_scene_and_everything_does_again_after_it() {
    let (service, core, client, notices) = recorded();

    service.host.pretend_scene(Some("s1"));
    every_path(&service, &client);
    // 场景里开对话（`miyu listen`）：「对话开着」也不弹，叫醒的那一声不响。
    service.switches.open.store(false, Ordering::SeqCst);
    service.switch(&json!({"to": "on"}), &client).unwrap();
    service.switches.open.store(false, Ordering::SeqCst);
    assert_eq!(drained(&notices), [], "nothing pops in a scene");

    service.host.pretend_scene(None);
    every_path(&service, &client);
    let shown = drained(&notices);
    let has = |test: &dyn Fn(&Notice) -> bool| shown.iter().any(test);
    for step in [
        Step::Recognition,
        Step::Speech,
        Step::Sending,
        Step::Model,
        Step::Microphone,
    ] {
        assert!(
            has(&|notice| matches!(notice, Notice::Trouble(at, _) if *at == step)),
            "{step:?}: {shown:?}"
        );
    }
    assert!(has(&|notice| *notice == Notice::NotHeard), "{shown:?}");
    assert!(
        has(&|notice| *notice == Notice::Heard("你好".to_string())),
        "{shown:?}"
    );
    assert!(
        has(&|notice| matches!(notice, Notice::Reply { done: true, text } if text == "在呢。")),
        "{shown:?}"
    );
    assert!(
        has(&|notice| *notice == Notice::ConversationOff),
        "{shown:?}"
    );
    core.close().unwrap();
}

/// 不在场景里、设置是「一直在听」的：照旧只弹出错（认成了什么、她答了什么、没听清不弹）。
#[test]
fn always_listening_outside_a_scene_still_shows_errors_only() {
    let (service, core, client, notices) = recorded();
    let always = json!({"voice-assistant.listening": "always"});
    *service.settings.lock().unwrap() =
        super::super::Settings::from_config(always.as_object().unwrap());
    every_path(&service, &client);
    let shown = drained(&notices);
    assert!(
        shown.iter().all(|notice| matches!(
            notice,
            Notice::Trouble(..) | Notice::OutOfCredit(..) | Notice::ConversationOff
        )),
        "{shown:?}"
    );
    let troubles = shown
        .iter()
        .filter(|notice| matches!(notice, Notice::Trouble(..)))
        .count();
    assert_eq!(troubles, 5, "{shown:?}");
    core.close().unwrap();
}
