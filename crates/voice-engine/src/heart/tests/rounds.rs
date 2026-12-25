//! 轮怎么开、怎么停：内容一起交；付费的名字按读音找；头脑不收、出错；外面开的一轮；换场景；在界面里按停止；停错了轮。

use voice_turn::{Outcome, State};

use super::stage::{Call, Stage};
use crate::{Control, Msg, RoundState, Thought, Written};

/// 外面开的轮从这里往上编。
const OUTSIDE: u64 = 1 << 32;

#[test]
fn everything_new_goes_into_one_round() {
    let mut stage = Stage::new();
    stage.voice(0, 3_000, &[("阿青", "大家好")]);
    let chats = [500, 1_000].map(|at| stage.chat(at));
    let paid = stage.paid(1_500, &["阿花"]);
    stage.advance(5_000);
    let spoken = paid + 1;
    let all = vec![chats[0], chats[1], paid, spoken];
    assert_eq!(stage.opened(), [(1, all)]);
}

/// 念出来的写成了别的字，读音一样就算念到了；没念到的再来，要补的名字是原来的写法。
#[test]
fn a_paid_name_is_matched_by_sound_and_asked_for_as_it_was_written() {
    let mut stage = Stage::new();
    stage.replies(&["谢谢小林！", "谢谢晓曼！"]);
    let paid = stage.paid(0, &["小满", "😀"]);
    stage.advance(20_000);
    assert_eq!(stage.names(), [vec![], vec!["小满".to_string()]]);
    assert_eq!(stage.settled(), [(paid, Outcome::Answered)]);
}

/// 主人自己打的字当人说的话：要回的有弹幕的，写好了不念，一起重新想；要回的全是人说的话，当场作废。
#[test]
fn what_the_owner_types_counts_as_speech() {
    let mut stage = Stage::new();
    stage.replies(&["回弹幕。"]);
    let chat = stage.chat(0);
    let typed = |stage: &mut Stage, at| {
        let id = stage.book.id();
        let text = "先说我这个".to_string();
        stage.at(at, Msg::Written(Written::Owner { id, text }));
        id
    };
    let first = typed(&mut stage, 100);
    assert!(!stage.calls().contains(&Call::Interrupt(1)));
    stage.advance(10_000);
    assert_eq!(stage.opened(), [(1, vec![chat]), (2, vec![chat, first])]);

    let mut stage = Stage::new();
    let first = typed(&mut stage, 0);
    let second = typed(&mut stage, 100);
    assert!(stage.calls().contains(&Call::Interrupt(1)));
    assert_eq!(stage.opened(), [(1, vec![first]), (2, vec![first, second])]);
}

/// 想着回弹幕的时候主播说了别的话：写好的不念，当没说出来的交给头脑，两样一起重新想；照样写一遍也念。没有字的声音不算。
#[test]
fn a_reply_written_without_hearing_the_talk_is_not_spoken() {
    for said in ["今天先到这里吧", ""] {
        let mut stage = Stage::new();
        stage.replies(&["回弹幕。", "回弹幕。"]);
        let chat = stage.chat_saying(0, "壁纸哪里找的");
        stage.voice(100, 1_000, &[("阿青", said)]);
        stage.advance(20_000);
        assert!(stage.heard().is_empty());
        assert_eq!(stage.settled()[0], (chat, Outcome::Answered));
        if said.is_empty() {
            assert!(stage.unsaid().is_empty());
            assert_eq!(stage.opened(), [(1, vec![chat])]);
        } else {
            assert_eq!(stage.unsaid(), ["回弹幕。"]);
            assert_eq!(stage.opened()[1], (2, vec![chat, chat + 1]));
            assert_eq!(stage.opened().len(), 2);
        }
    }
}

/// 写好了、还在合成，主播叫了它：作废重新想。弹幕写过回答，没有人听到；主播的话不算，念完过一句的也不算。
#[test]
fn a_text_whose_answer_was_still_being_synthesized_is_marked_unheard() {
    let last = |stage: &Stage| {
        let opened = stage.pick(|call| match call {
            Call::Open { items, unheard, .. } => Some((items, unheard)),
            _ => None,
        });
        opened.last().cloned().expect("开过")
    };
    let mut stage = Stage::new();
    stage.auto_synth = false;
    stage.voice(0, 1_000, &[("阿青", "今天先到这里吧")]);
    let chat = stage.chat_saying(500, "壁纸哪里找的");
    stage.advance(3_000);
    let first = chat + 1;
    assert_eq!(last(&stage), (vec![chat, first], vec![]));
    stage.text(3_100, 1, "回弹幕。后面还没写完");
    let line = stage.say(3_200, "小满，等一下");
    assert_eq!(last(&stage), (vec![chat, first, line], vec![chat]));
    assert_eq!(stage.unsaid(), ["回弹幕。"]);

    // 做满两分钟收住的时候，前一句念完了，或者正等着没人说话、后来念完了：下一轮只补名字。
    for made in [200, 119_950] {
        let mut stage = Stage::new();
        stage.auto_synth = false;
        let gift = stage.paid(0, &["阿花"]);
        stage.think(50, Thought::Working { round: 1 });
        stage.text(100, 1, "谢谢你的礼物。祝你开心。后面还没写完");
        stage.voice(119_600, 700, &[("阿青", "")]);
        stage.synth(made, Ok(500));
        stage.advance(125_000);
        assert_eq!(stage.plays(), ["谢谢你的礼物。"]);
        assert_eq!(stage.unsaid(), ["祝你开心。"]);
        assert_eq!(last(&stage), (vec![gift], vec![]));
        assert_eq!(stage.opened().len(), 2);
    }
}

/// 按了「对它说」以后的第一句当叫了它：在想怎么回弹幕的作废，两样一起重新想；再下一句不算。
#[test]
fn the_first_words_after_the_key_void_the_thinking() {
    for pressed in [false, true] {
        let mut stage = Stage::new();
        let chat = stage.chat(0);
        if pressed {
            stage.press(100, Control::Talk(true));
        }
        stage.voice(200, 1_000, &[("阿青", "帮我看看这个")]);
        stage.voice(4_000, 1_000, &[("阿青", "就是这里")]);
        stage.advance(7_000);
        assert_eq!(stage.calls().contains(&Call::Interrupt(1)), pressed);
        assert!(!stage.calls().contains(&Call::Interrupt(2)));
        assert_eq!(stage.opened()[0], (1, vec![chat]));
        assert_eq!(stage.opened().len(), 1 + usize::from(pressed));
    }
}

/// 想着回弹幕的时候主播自己回了它：作废，两样一起重新想。说的是别的、对得上的是还没交给它的那一条，都不作废。
#[test]
fn the_streamer_answering_the_chat_voids_the_thinking() {
    let said = "动化是可以关的，设置里有开关";
    for (chat, later, voids) in [
        ("那个动画能关掉吗", "壁纸哪里找的", true),
        ("壁纸哪里找的", "那个动画能关掉吗", false),
    ] {
        let mut stage = Stage::new();
        let first = stage.chat_saying(0, chat);
        let second = stage.chat_saying(100, later);
        let spoken = stage.say(500, said);
        assert_eq!(stage.calls().contains(&Call::Interrupt(1)), voids);
        let mut want = vec![(1, vec![first])];
        if voids {
            want.push((2, vec![first, second, spoken]));
        }
        assert_eq!(stage.opened(), want);
    }
    // 主人打字回的也算。
    let mut stage = Stage::new();
    let chat = stage.chat_saying(0, "GTA5 好玩吗");
    let id = stage.book.id();
    let text = "gta5 还行".to_string();
    stage.at(100, Msg::Written(Written::Owner { id, text }));
    assert_eq!(stage.opened(), [(1, vec![chat]), (2, vec![chat, id])]);
}

/// 头脑收不下的：开轮当出错，过 2 秒再开；并进去的当没并成。都不会等。
#[test]
fn a_brain_that_takes_nothing_does_not_leave_it_waiting() {
    let mut stage = Stage::new();
    stage.refuse(true);
    let chat = stage.chat(0);
    assert_eq!(stage.heart.state(), State::Listen);
    stage.refuse(false);
    stage.advance(2_000);
    assert_eq!(stage.opened()[1..], [(2, vec![chat])]);

    stage.think(2_100, Thought::Working { round: 2 });
    stage.refuse(true);
    stage.voice(3_000, 1_000, &[("阿青", "还有这个")]);
    stage.advance(4_900);
    stage.refuse(false);
    assert!(stage.calls().contains(&Call::Join(2, 2)));
    stage.end(5_000, 2);
    stage.advance(8_000);
    assert_eq!(
        stage.opened().last(),
        Some(&(4, vec![2])),
        "第 3 轮也没收下"
    );
}

#[test]
fn a_failed_round_is_tried_once_more() {
    let mut stage = Stage::new();
    let chat = stage.chat(0);
    stage.think(500, Thought::Failed { round: 1 });
    stage.advance(3_000);
    assert_eq!(stage.opened(), [(1, vec![chat]), (2, vec![chat])]);
    stage.think(3_100, Thought::Failed { round: 2 });
    stage.advance(10_000);
    assert_eq!(stage.opened().len(), 2);
    assert_eq!(stage.settled(), [(chat, Outcome::Answered)]);
}

/// 查好了、还没合成好的时候主播说了一句：没并进去，写好的不念了。那条弹幕没有回过，和这句话一起重新想（模拟直播 `lv91-6` 的
/// D12）。写在听到这句话以前、以后，头脑说没说过结束了，都一样。
#[test]
fn a_text_whose_answer_was_never_read_is_given_again() {
    for (written, ended) in [(200, true), (3_050, true), (3_050, false)] {
        let mut stage = Stage::new();
        stage.auto_synth = false;
        let chat = stage.chat(0);
        stage.think(100, Thought::Working { round: 1 });
        if written < 1_000 {
            stage.text(written, 1, "查到了。");
            stage.end(300, 1);
        }
        let line = stage.say(1_100, "我接着说");
        assert!(stage.calls().contains(&Call::Join(1, line)));
        if written > 1_000 {
            stage.text(written, 1, "查到了。");
            if ended {
                stage.end(3_060, 1);
            }
        }
        let joined = false;
        let (round, id) = (1, line);
        stage.think(3_100, Thought::Joined { round, id, joined });
        assert_eq!(stage.opened()[1..], [(2, vec![chat, line])]);
        let unheard = stage.pick(|call| match call {
            Call::Open { unheard, .. } => Some(unheard),
            _ => None,
        });
        assert_eq!(unheard[1..], [vec![chat]]);
        assert_eq!(stage.unsaid(), ["查到了。"]);
        assert_eq!((stage.settled(), stage.plays()), (vec![], vec![]));
    }
}

/// 写好的作废了，它听到这句话以后选了不说：是它的决定，弹幕不再交。没有选、只是没有再写的，再交。
#[test]
fn a_text_it_chose_not_to_answer_is_not_given_again() {
    for silent in [true, false] {
        let mut stage = Stage::new();
        stage.auto_synth = false;
        let chat = stage.chat(0);
        stage.text(100, 1, "我查一下。");
        stage.think(200, Thought::Working { round: 1 });
        let line = stage.say(1_100, "不用查了");
        let (round, id, joined) = (1, line, true);
        stage.think(3_100, Thought::Joined { round, id, joined });
        let end = if silent {
            Thought::Silent { round }
        } else {
            Thought::Ended { round }
        };
        stage.think(3_200, end);
        let rest = if silent {
            vec![]
        } else {
            vec![(2, vec![chat])]
        };
        assert_eq!(stage.opened()[1..], rest);
        assert_eq!(stage.settled().len(), if silent { 2 } else { 1 });
    }
}

/// 外面开的一轮：写的照念，开它的那一条有结局；上一轮没念完的先念完。
#[test]
fn a_foreign_round_is_read_after_what_was_already_written() {
    let mut stage = Stage::new();
    stage.replies(&["好，交给它去查。"]);
    let first = stage.say(0, "小满，查一下");
    stage.advance(2_960);
    let report = stage.foreign(2_970, OUTSIDE, false);
    stage.text(2_980, OUTSIDE, "查到了。");
    stage.end(2_990, OUTSIDE);
    stage.advance(20_000);
    assert_eq!(stage.plays(), ["好，交给它去查。", "查到了。"]);
    let outcomes: Vec<u64> = stage.settled().into_iter().map(|(id, _)| id).collect();
    assert_eq!(outcomes, [first, report]);
    let states = [RoundState::Started, RoundState::Ended];
    assert_eq!(stage.states(OUTSIDE), states);
}

/// 安静期里：子代理的回报打断，过后再说；主人在网页上打的字照念，并且结束安静期。
#[test]
fn a_foreign_round_in_the_quiet_time() {
    for owner in [false, true] {
        let mut stage = Stage::new();
        stage.press(0, Control::Stop);
        let id = stage.foreign(1_000, OUTSIDE, owner);
        stage.text(1_100, OUTSIDE, "查到了。");
        if owner {
            stage.end(1_200, OUTSIDE);
        }
        stage.advance(29_000);
        let interrupted = stage.calls().contains(&Call::Interrupt(OUTSIDE));
        assert_eq!(interrupted, !owner);
        assert_eq!(stage.plays().len(), usize::from(owner));
        stage.advance(30_000);
        let later: Vec<Vec<u64>> = stage.opened().into_iter().map(|one| one.1).collect();
        assert_eq!(later, if owner { vec![] } else { vec![vec![id]] });
    }
}

/// 外面开的一轮还在等前一轮的句子合成完，这时让它停：两轮一起停、一起有结局。不然停下以后它才开始，又念出来。
#[test]
fn a_stop_also_reaches_a_foreign_round_that_is_still_waiting() {
    let mut stage = Stage::new();
    stage.auto_synth = false;
    let first = stage.say(0, "小满，说点什么");
    stage.text(2_000, 1, "一句。");
    stage.end(2_010, 1);
    let typed = stage.foreign(2_020, OUTSIDE, true);
    stage.text(2_030, OUTSIDE, "我来念。");
    stage.press(2_100, Control::Stop);
    let dropped = [(typed, Outcome::Dropped), (first, Outcome::Dropped)];
    assert_eq!(stage.settled(), dropped);
    assert!(stage.calls().contains(&Call::Interrupt(OUTSIDE)));
    stage.auto_synth = true;
    stage.advance(60_000);
    assert!(stage.plays().is_empty());
}

/// 我们的轮刚结束、外面的刚开，停下来的是外面那一轮：照出错算，开它的那一条下一轮照样回。
#[test]
fn a_foreign_round_stopped_by_mistake_is_answered_in_the_next_one() {
    let mut stage = Stage::new();
    let id = stage.foreign(0, OUTSIDE, true);
    stage.think(200, Thought::Failed { round: OUTSIDE });
    stage.replies(&["在的。"]);
    stage.advance(10_000);
    assert_eq!(stage.opened(), [(1, vec![id])]);
    assert_eq!(stage.plays(), ["在的。"]);
    assert_eq!(stage.settled(), [(id, Outcome::Answered)]);
}

/// 换场景：当场停，什么都不留，也没有安静期；排着的外面开的一轮也一起有结局。
#[test]
fn a_scene_change_drops_everything_and_has_no_quiet_time() {
    let mut stage = Stage::new();
    stage.replies(&["一二三四。五六七八。"]);
    let first = stage.say(0, "小满，说点什么");
    let chat = stage.chat(3_200);
    let paid = stage.paid(3_300, &["阿花"]);
    stage.press(3_500, Control::Scene);
    assert!(stage.calls().contains(&Call::Stop));
    let mut dropped: Vec<u64> = stage.settled().into_iter().map(|(id, _)| id).collect();
    dropped.sort_unstable();
    assert_eq!(dropped, [first, chat, paid]);
    let new = stage.chat(3_600);
    assert_eq!(stage.opened().last(), Some(&(2, vec![new])));
}

/// 有人在界面里按了停止：当「让它停」，带安静期。作废了的轮晚到的不算。
#[test]
fn stopping_it_in_the_interface_is_a_stop() {
    let mut stage = Stage::new();
    stage.replies(&["一二三四。五六七八。"]);
    let id = stage.say(0, "小满，说点什么");
    stage.think(3_500, Thought::Stopped { round: 1 });
    assert_eq!(stage.settled(), [(id, Outcome::Dropped)]);
    stage.chat(4_000);
    stage.advance(30_000);
    assert_eq!((stage.plays().len(), stage.opened().len()), (1, 1));
    stage.advance(33_500);
    assert_eq!(stage.opened().len(), 2);
    stage.think(34_000, Thought::Stopped { round: 1 });
    assert_eq!(stage.heart.state(), State::Think);
}
