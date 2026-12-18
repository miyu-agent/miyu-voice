//! 施工 LV-6（2026-12-15 定的两个默认值）：试用包真正用的场控配置（`EngineConfig::default()`）和第二个人声检测器的
//! `PAUSE` 合起来，容得下半秒左右的一声（施工 LV-62 起算短的一声：开口就停、人声结束以后重播，不留着这一轮）。不用模型
//! 文件：人声的时刻照 28 分钟录音上量到的样子写。
//!
//! 量到的样子（`lv6/` 的回放）：Silero 报开口比真实的开口晚约 314 毫秒；人声停下以后，第二个检测器在 `PAUSE` 秒后报停顿，
//! 结束在 0.6 秒后报。录音上 0.5～0.7 秒那一档里最长的一段，Silero 看到的长度是 0.68 秒。

use std::time::Duration;

use voice_engine::EngineConfig;
use voice_floor::{Action, Event, Floor, Judged, Sentence, To};
use voice_hear::sherpa::PAUSE;

/// 场控照 `deadline()` 走到 `until`（到点的都交「到点了」），再交 `event`；交回所有动作。
fn at(floor: &mut Floor, until: u64, event: Event, out: &mut Vec<Action>) {
    while let Some(due) = floor.deadline().filter(|due| *due <= until) {
        out.extend(floor.handle(due, Event::Tick));
    }
    out.extend(floor.handle(until, event));
}

/// AI 在说一句 10 秒的话时，进来一段 Silero 看到的长度是 `voiced` 毫秒的人声：交回场控做了什么。
fn blip(voiced: u64) -> Vec<Action> {
    let config = EngineConfig::default();
    let mut floor = Floor::new(config.floor, config.seed);
    let mut out = Vec::new();
    let judged = Judged {
        speaker: "阿明".to_string(),
        to: To::Ai,
        line: "L1".to_string(),
        end: 0,
    };
    at(&mut floor, 0, Event::Judged(judged), &mut out);
    let sentence = Sentence {
        round: 1,
        id: 1,
        text: "好的。".to_string(),
        duration: 10_000,
    };
    at(&mut floor, 10, Event::Sentence(sentence), &mut out);
    at(&mut floor, 20, Event::PlayStarted { id: 1 }, &mut out);
    let pause = u64::try_from(Duration::from_secs_f32(PAUSE).as_millis()).unwrap_or(u64::MAX);
    let (onset, stop) = (2_000, 2_000 + voiced);
    at(
        &mut floor,
        onset + 314,
        Event::Onset { at: onset },
        &mut out,
    );
    at(
        &mut floor,
        stop + pause,
        Event::Pause { at: stop },
        &mut out,
    );
    at(&mut floor, stop + 600, Event::Quiet { at: stop }, &mut out);
    at(&mut floor, stop + 5_000, Event::Tick, &mut out);
    out
}

#[test]
fn half_a_second_of_voice_is_a_short_blip_with_the_trial_defaults() {
    // 端到端「短促的一声」（0.4 秒的声音，Silero 看到 0.59 秒）和录音上 0.5～0.7 秒那一档里最长的（0.68 秒）：算短的一声。
    // 原来是只压低、恢复；施工 LV-62 起开口就停下这一句（`Hold`），人声结束以后从头重播，这一轮不留着、不打断。
    for voiced in [590, 680] {
        let actions = blip(voiced);
        assert!(
            actions.contains(&Action::Hold { id: 1 }),
            "{voiced}: {actions:?}"
        );
        assert_eq!(
            actions
                .iter()
                .filter(|action| **action == Action::Play { id: 1 })
                .count(),
            2,
            "{voiced} ms of voice: replayed once: {actions:?}"
        );
        assert!(
            !actions.iter().any(|action| matches!(
                action,
                Action::Stop | Action::Park { .. } | Action::Interrupt { .. } | Action::Duck
            )),
            "{voiced} ms of voice parked or cut the round: {actions:?}"
        );
    }
    // 一秒的人声照样停下、留着（施工 LV-47：`Hold`、`Park`，人说完以后接着说）。
    let actions = blip(1_000);
    assert!(
        actions
            .iter()
            .any(|action| matches!(action, Action::Hold { .. })),
        "{actions:?}"
    );
    assert!(actions.contains(&Action::Park { round: 1 }), "{actions:?}");
}
