//! 直播里真的出过的七类毛病，各一条，从听到的、收到的一直走到交给头脑的、念出来的。

use voice_turn::{Outcome, State};

use super::stage::{Call, Stage};
use crate::{Control, Thought};

/// 每一条最后在几轮里算回过了。
fn answers(stage: &Stage, id: u64) -> usize {
    let settled = stage.settled();
    settled.iter().filter(|(of, _)| *of == id).count()
}

#[test]
fn trouble_1_an_answered_chat_is_not_answered_again() {
    let mut stage = Stage::new();
    stage.replies(&["第一条回了。", "第二条回了。", "听到了。"]);
    let one = stage.chat(0);
    let two = stage.chat(5_000);
    let said = stage.say(10_000, "这个好玩");
    stage.advance(120_000);
    let each = [(1, vec![one]), (2, vec![two]), (3, vec![said])];
    assert_eq!(stage.opened(), each);
    assert_eq!(stage.plays().len(), 3);
}

/// 回到一半被打断的那一句算回过了，下一轮只回新说的。
#[test]
fn trouble_2_one_sentence_is_not_answered_twice() {
    let mut stage = Stage::new();
    stage.replies(&["先选甲。再点安装。", "知道了。"]);
    let one = stage.say(0, "小满，讲讲怎么装");
    let two = stage.say(3_100, "等一下我先喝口水");
    stage.advance(120_000);
    assert_eq!(stage.opened(), [(1, vec![one]), (2, vec![two])]);
    assert_eq!((answers(&stage, one), answers(&stage, two)), (1, 1));
}

#[test]
fn trouble_3_a_correction_drops_everything_written_before_it() {
    let mut stage = Stage::new();
    stage.replies(&["先选甲。再点安装。最后重启。", "好，选乙。"]);
    stage.say(0, "小满，讲讲怎么装");
    stage.say(3_100, "不对，是乙");
    stage.advance(120_000);
    assert_eq!(stage.plays(), ["先选甲。", "好，选乙。"]);
}

/// 按键闭嘴：在念、写好了还没合成完、还在想，三种时候都不再出声，核心那一轮晚到的字也不念。
#[test]
fn trouble_4_after_the_key_it_stays_quiet() {
    for (at, plays) in [(3_500, 1), (2_950, 0), (2_500, 0)] {
        let mut stage = Stage::new();
        stage.replies(&["第一句说完了。第二句也说完了。"]);
        let id = stage.say(0, "小满，说点什么");
        stage.press(at, Control::Stop);
        stage.text(at + 100, 1, "还有第三句。");
        stage.end(at + 200, 1);
        stage.advance(120_000);
        assert_eq!(stage.plays().len(), plays, "{at}");
        assert_eq!(stage.settled(), [(id, Outcome::Dropped)]);
        assert_eq!(stage.opened().len(), 1);
    }
}

/// 它在念、有人在说话的时候来的弹幕：都完了才开始想，一起交。
#[test]
fn trouble_5_nothing_is_written_ahead_of_time() {
    let mut stage = Stage::new();
    stage.clip_ms = 4_000;
    stage.replies(&["慢慢说一句。"]);
    stage.say(0, "小满，说点什么");
    let mut chats = vec![stage.chat(4_000), stage.chat(5_000)];
    // 念到 7 秒；6.5 秒又有人开口（6.8 秒报），说到 9 秒。
    stage.voice(6_500, 2_500, &[("阿青", "嗯")]);
    chats.push(stage.chat(8_000));
    stage.advance(9_899);
    assert_eq!(stage.opened().len(), 1);
    stage.advance(9_900);
    let (_, items) = &stage.opened()[1];
    assert!(chats.iter().all(|id| items.contains(id)), "{items:?}");
}

#[test]
fn trouble_6_a_sentence_is_started_at_most_twice() {
    let mut stage = Stage::new();
    stage.clip_ms = 5_000;
    stage.replies(&["这一句要念很久很久。后面还有一句。"]);
    let id = stage.say(0, "小满，说点什么");
    for n in 0..10 {
        stage.voice(3_200 + n * 3_000, 400, &[("阿青", "")]);
    }
    stage.advance(120_000);
    assert_eq!(stage.plays().len(), 2);
    assert_eq!(stage.settled(), [(id, Outcome::Answered)]);
}

/// 嘴、头脑、认字各坏一次，再放十分钟：每分钟一条弹幕，来了就开轮。
#[test]
fn trouble_7_a_quiet_room_never_stops_taking_chats() {
    let troubles: [fn(&mut Stage); 4] = [
        // 嘴收下了一句，再也不报。
        |stage| {
            stage.auto_mouth = false;
            stage.replies(&["一句。"]);
            stage.say(0, "小满，在吗");
            stage.advance(30_000);
            stage.auto_mouth = true;
        },
        // 认字一直不回来。
        |stage| {
            stage.auto_ear = false;
            stage.voice(0, 1_000, &[("阿青", "")]);
        },
        // 头脑一次都不收。
        |stage| {
            stage.refuse(true);
            stage.say(0, "小满，在吗");
            stage.advance(30_000);
            stage.refuse(false);
        },
        // 手上的活没有人要它做，一直不完。
        |stage| {
            stage.chat(0);
            stage.think(100, Thought::Working { round: 1 });
        },
    ];
    for (trouble, index) in troubles.into_iter().zip(1..) {
        let mut stage = Stage::new();
        trouble(&mut stage);
        for minute in 3..13 {
            stage.replies.clear();
            stage.replies(&["收到。"]);
            let at = minute * 60_000;
            let id = stage.chat(at);
            let opened = stage.opened();
            assert!(opened.last().unwrap().1.contains(&id), "{index}: {minute}");
            stage.advance(at + 30_000);
            assert_eq!(stage.heart.state(), State::Listen);
            assert!(stage.settled().contains(&(id, Outcome::Answered)));
        }
        assert!(stage.plays().len() >= 10);
        let settled = |call: &Call| matches!(call, Call::Settle(..));
        assert!(stage.calls().iter().any(settled));
    }
}
