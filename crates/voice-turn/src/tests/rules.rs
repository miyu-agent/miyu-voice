//! 规则 1 到 5。

use super::{Stage, again, answered, cut, dropped, heard, interrupt, open, open_with, say, settle};
use crate::{Action, Event, Outcome, State, Step};

#[test]
fn rule_1_everything_new_goes_into_one_round_once_the_words_are_known() {
    let mut stage = Stage::default();
    stage.voice();
    assert_eq!(stage.text(1), []);
    assert_eq!(stage.paid(2, "小明"), []);
    assert_eq!(stage.after(500), []);
    assert_eq!(stage.hush(), []);
    assert_eq!(stage.after(400), []);
    assert_eq!(stage.heard(3), [open(1, &[1, 2, 3])]);
    assert_eq!(stage.turn.state(), State::Think);
}

#[test]
fn rule_1_only_the_owners_words_make_an_owner_round() {
    let mut stage = Stage::default();
    assert_eq!(stage.says(1), [open_with(1, &[1], true, &[])]);
}

#[test]
fn rule_1_words_are_waited_for_three_seconds_and_still_count_later() {
    let mut stage = Stage::default();
    stage.voice();
    stage.text(1);
    stage.hush();
    assert_eq!(stage.after(2_999), []);
    assert_eq!(stage.after(1), [open(1, &[1])]);
    stage.after(500);
    assert_eq!(stage.heard(2), []);
    // 它没听到这句，写好了不念，一起重新想（规则 2）。
    let next = [interrupt(1), again(2, &[1, 2], &[1], &[])];
    assert_eq!(stage.wrote(1, 1, "回弹幕。"), next);
}

#[test]
fn rule_1_a_round_takes_64_the_paid_ones_and_the_latest() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.paid(2, "小明");
    let mut out = Vec::new();
    for id in 3..=70 {
        out.extend(stage.text(id));
    }
    assert_eq!(out, (3..=7).map(dropped).collect::<Vec<_>>());
    let mut kept = vec![2];
    kept.extend(8..=70);
    let out = stage.step(1, Step::Silent);
    assert_eq!(out, [settle(1, Outcome::Silent), open(2, &kept)]);
}

#[test]
fn rule_1_paid_ones_that_do_not_fit_stay_new() {
    let mut stage = Stage::default();
    stage.voice();
    stage.text(1);
    let mut out = Vec::new();
    for id in 2..=67 {
        out.extend(stage.on(Event::Paid { id, names: vec![] }));
    }
    assert_eq!(out, [dropped(1)]);
    stage.hush();
    let first: Vec<u64> = (2..=65).collect();
    assert_eq!(stage.unheard(), [open(1, &first)]);
    let out = stage.step(1, Step::Silent);
    assert_eq!(out.last(), Some(&open(2, &[66, 67])));
}

#[test]
fn rule_2_words_void_the_thinking_about_words_and_those_stay_new() {
    let mut stage = Stage::default();
    let mine = |round, items: &[u64]| open_with(round, items, true, &[]);
    assert_eq!(stage.says(1), [mine(1, &[1])]);
    stage.voice();
    assert_eq!(stage.wrote(1, 1, "写好了。"), []);
    stage.hush();
    assert_eq!(stage.after(300), []);
    assert_eq!(stage.heard(2), [interrupt(1), mine(2, &[1, 2])]);
    // 作废了的那一轮晚到的，不理。
    assert_eq!(stage.wrote(1, 2, "旧的。"), []);
    assert_eq!(stage.step(1, Step::Ended), []);
}

/// 弹幕、礼物、外面来的回报，不管一起要回的有没有人说的话：说话不作废，写好等安静；它没听到的话和要回的一起重新想。
#[test]
fn rule_2_thinking_about_more_than_words_goes_on_and_the_words_wait() {
    for kind in 0..2 {
        let mut stage = Stage::default();
        stage.voice();
        if kind == 0 {
            stage.text(1);
        } else {
            stage.on(Event::Paid {
                id: 1,
                names: vec![],
            });
        }
        stage.hush();
        assert_eq!(stage.heard(2), [open(1, &[1, 2])]);
        assert_eq!(stage.says(3), []);
        // 很长的一句也不作废。
        stage.voice();
        assert_eq!(stage.after(5_000), []);
        assert_eq!(stage.wrote(1, 1, "写好了。"), []);
        assert_eq!(stage.wrote(1, 2, "第二句。"), []);
        stage.hush();
        assert_eq!(stage.after(300), []);
        let next = [interrupt(1), again(2, &[1, 2, 3, 4], &[1], &[])];
        assert_eq!(stage.heard(4), next);
        // 这一次全听到了。
        assert_eq!(stage.wrote(2, 1, "写好了。"), [say(2, 1)]);
        assert_eq!(stage.wrote(2, 2, "第二句。"), []);
        assert_eq!(stage.read(2, 1), [say(2, 2)]);
        assert_eq!(stage.step(2, Step::Ended), []);
        let all = [1, 2, 3, 4].map(answered);
        assert_eq!(stage.read(2, 2), all);
    }
}

/// 叫了它（叫名字、按键以后的第一句，不管是谁说的）：出声的时候还不知道，认出字的那一刻才作废。
#[test]
fn rule_2_being_called_voids_it_once_the_words_are_known() {
    for written in [false, true] {
        let mut stage = Stage::default();
        stage.text(1);
        stage.voice();
        assert_eq!(stage.after(2_000), []);
        if written {
            stage.wrote(1, 1, "写好了。");
            stage.step(1, Step::Ended);
        }
        assert_eq!(stage.hush(), []);
        assert_eq!(stage.after(600), []);
        let voice = stage.voice;
        let out = stage.on(Event::Heard {
            voice,
            id: 2,
            owner: false,
            named: true,
            same: false,
            stop: false,
        });
        // 已经写完了的没有可打断的；写好过的，写明没有人听到。
        let want = if written {
            vec![again(2, &[1, 2], &[1], &[])]
        } else {
            vec![interrupt(1), open(2, &[1, 2])]
        };
        assert_eq!(out, want);
    }
}

/// 想着回弹幕的时候，主播说的是同一件事：这一轮作废，两样一起重新想。开口以后才说的照规则 3，不另外作废。
#[test]
fn rule_2_words_about_the_same_thing_void_it() {
    let same = |stage: &mut Stage, id| {
        let voice = stage.voice;
        stage.on(Event::Heard {
            voice,
            id,
            owner: true,
            named: false,
            same: true,
            stop: false,
        })
    };
    let mut stage = Stage::default();
    stage.text(1);
    stage.wrote(1, 1, "写好了。");
    assert_eq!(stage.turn.state(), State::Speak);
    let mut stage = Stage::default();
    stage.text(1);
    stage.voice();
    stage.wrote(1, 1, "写好了。");
    assert_eq!(stage.hush(), []);
    let next = again(2, &[1, 2], &[1], &[]);
    assert_eq!(same(&mut stage, 2), [interrupt(1), next]);
    assert_eq!(stage.wrote(2, 1, "补一句。"), [say(2, 1)]);
    stage.voice();
    stage.hush();
    let next = again(3, &[1, 3], &[1], &[]);
    let over = [cut(2, 1), interrupt(2), answered(2), next];
    assert_eq!(same(&mut stage, 3), over);
    // 安静期里不当叫它。
    stage.on(Event::Stop);
    stage.voice();
    stage.hush();
    assert_eq!(same(&mut stage, 4), []);
}

/// 等着念的时候只有手上这一轮：再来什么、它写完了，都不开别的轮。
#[test]
fn rule_2_nothing_else_is_written_while_a_line_waits() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.voice();
    stage.wrote(1, 1, "写好了。");
    assert_eq!(stage.step(1, Step::Ended), []);
    assert_eq!([stage.text(2), stage.paid(3, "小明")], [[], []]);
    assert_eq!(stage.after(8_000), []);
    assert_eq!(stage.turn.state(), State::Think);
    stage.hush();
    assert_eq!(stage.unheard(), [say(1, 1)]);
    let next = open(2, &[2, 3]);
    assert_eq!(stage.read(1, 1), [answered(1), next]);
}

/// 一直不停地说：写好以后又认出了一句，还有人在出声，就作废，不留到很久以后。还没写好的接着想。
#[test]
fn rule_2_a_written_line_does_not_wait_through_endless_talk() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.voice();
    // 每一句还没认完，下一句就开始了。
    for (id, wants) in [(2, vec![]), (3, vec![interrupt(1)])] {
        stage.after(2_000);
        if id == 3 {
            assert_eq!(stage.wrote(1, 1, "写好了。"), []);
        }
        stage.hush();
        stage.after(200);
        stage.voice();
        assert_eq!(stage.on(heard(stage.voice - 1, id)), wants);
    }
    stage.hush();
    assert_eq!(stage.unheard(), [again(2, &[1, 2, 3], &[1], &[])]);
}

#[test]
fn rule_2_800_ms_of_voice_void_the_thinking_about_words() {
    let mut stage = Stage::default();
    stage.says(1);
    stage.voice();
    assert_eq!(stage.after(799), []);
    assert_eq!(stage.after(1), [interrupt(1)]);
    assert_eq!(stage.turn.state(), State::Listen);
    assert_eq!(stage.after(5_000), []);
    stage.hush();
    assert_eq!(stage.unheard(), [open_with(2, &[1], true, &[])]);
}

#[test]
fn rule_2_a_cough_only_holds_the_first_line_back() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.voice();
    stage.after(300);
    assert_eq!(stage.wrote(1, 1, "你好。"), []);
    assert_eq!(stage.hush(), []);
    assert_eq!(stage.after(100), []);
    assert_eq!(stage.unheard(), [say(1, 1)]);
}

#[test]
fn rule_3_the_voice_stops_at_once_and_words_void_the_rest() {
    let mut stage = Stage::default();
    stage.text(1);
    assert_eq!(stage.wrote(1, 1, "第一句。"), [say(1, 1)]);
    assert_eq!(stage.wrote(1, 2, "第二句。"), []);
    assert_eq!(stage.turn.state(), State::Speak);
    assert_eq!(stage.voice(), [Action::Hush]);
    stage.after(300);
    stage.hush();
    let out = stage.heard(2);
    // 第一句没念完：那条弹幕没算回过（规则 7），和这句话一起重新想。
    let next = again(2, &[1, 2], &[1], &[]);
    assert_eq!(out, [cut(1, 1), interrupt(1), next]);
}

#[test]
fn rule_3_800_ms_of_voice_void_the_rest_without_words() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.wrote(1, 1, "第一句。");
    stage.wrote(1, 2, "第二句。");
    stage.step(1, Step::Ended);
    assert_eq!(stage.voice(), [Action::Hush]);
    assert_eq!(stage.after(799), []);
    assert_eq!(stage.after(1), [cut(1, 1)]);
    stage.hush();
    assert_eq!(stage.unheard(), [again(2, &[1], &[1], &[])]);
}

/// 没有停在半句上的也要报没说完：两句之间、还没写完、最后一句快念完。都说完了的、还没开口的不报。
#[test]
fn rule_3_a_reply_broken_off_between_lines_is_told() {
    let broken = |out: &[Action]| {
        let is_cut = |one: &&Action| matches!(one, Action::Cut { .. });
        out.iter().filter(is_cut).cloned().collect::<Vec<_>>()
    };
    let between = |round| Action::Cut {
        round,
        line: None,
        stopped: false,
    };
    // 还在写、写好的都念完了。
    let mut stage = Stage::default();
    stage.text(1);
    stage.wrote(1, 1, "第一句。");
    stage.read(1, 1);
    assert_eq!(broken(&stage.says(2)), [between(1)]);
    // 快念完的让它念完，后面的作废。
    for more in [true, false] {
        let mut stage = Stage::default();
        stage.text(1);
        stage.wrote(1, 1, "第一句。");
        if more {
            stage.wrote(1, 2, "第二句。");
        }
        stage.step(1, Step::Ended);
        let left_ms = 400;
        stage.step(1, Step::Reading { line: 1, left_ms });
        stage.voice();
        stage.hush();
        let told = if more { vec![between(1)] } else { vec![] };
        assert_eq!(broken(&stage.heard(2)), told);
    }
    // 想的时候作废的，还没有说。
    let mut stage = Stage::default();
    stage.says(1);
    assert_eq!(broken(&stage.says(2)), []);
}

#[test]
fn rule_3_after_a_cough_the_line_is_read_again_only_once() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.wrote(1, 1, "第一句。");
    stage.wrote(1, 2, "第二句。");
    assert_eq!(stage.coughs(), [Action::Hush, say(1, 1)]);
    let out = stage.coughs();
    let next = again(2, &[1], &[1], &[]);
    assert_eq!(out, [Action::Hush, cut(1, 1), interrupt(1), next]);
}

#[test]
fn rule_3_each_line_may_be_read_again_once() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.wrote(1, 1, "第一句。");
    stage.wrote(1, 2, "第二句。");
    stage.coughs();
    assert_eq!(stage.read(1, 1), [say(1, 2)]);
    assert_eq!(stage.coughs(), [Action::Hush, say(1, 2)]);
}

#[test]
fn rule_3_less_than_half_a_second_is_read_to_the_end() {
    for (left_ms, stops) in [(500, true), (499, false)] {
        let mut stage = Stage::default();
        stage.text(1);
        stage.wrote(1, 1, "第一句。");
        stage.wrote(1, 2, "第二句。");
        let left_ms = left_ms + 1_000;
        stage.step(1, Step::Reading { line: 1, left_ms });
        stage.after(1_000);
        assert_eq!(stage.voice().contains(&Action::Hush), stops);
        if !stops {
            stage.after(400);
            assert_eq!(stage.read(1, 1), [], "下一句要等人说完");
            stage.hush();
            assert_eq!(stage.unheard(), [say(1, 2)]);
        }
    }
}

#[test]
fn rule_4_texts_and_gifts_never_interrupt() {
    let mut stage = Stage::default();
    stage.text(1);
    assert_eq!([stage.text(2), stage.paid(3, "小明")], [[], []]);
    stage.wrote(1, 1, "第一句。");
    assert_eq!([stage.text(4), stage.paid(5, "小红")], [[], []]);
    stage.step(1, Step::Working);
    assert_eq!(stage.turn.state(), State::Work);
    assert_eq!([stage.text(6), stage.paid(7, "小刚")], [[], []]);
    stage.read(1, 1);
    let out = stage.step(1, Step::Ended);
    assert_eq!(out, [answered(1), open(2, &[2, 3, 4, 5, 6, 7])]);
}

#[test]
fn rule_5_words_join_the_work_and_only_the_voice_stops() {
    let mut stage = Stage::default();
    stage.says(1);
    stage.wrote(1, 1, "我查一下。");
    stage.wrote(1, 2, "马上。");
    assert_eq!(stage.step(1, Step::Working), []);
    assert_eq!(stage.voice(), [Action::Hush]);
    stage.hush();
    let join = Action::Join { round: 1, id: 2 };
    assert_eq!(stage.heard(2), [cut(1, 1), join]);
    assert_eq!(stage.turn.state(), State::Work);
    let joined = Step::Joined {
        id: 2,
        joined: true,
    };
    assert_eq!(stage.step(1, joined), []);
    assert_eq!(stage.wrote(1, 3, "查到了。"), [say(1, 3)]);
    assert_eq!(stage.step(1, Step::Ended), []);
    assert_eq!(stage.read(1, 3), [answered(1), answered(2)]);
}

/// 想的时候留给下一轮的话，一开始用工具就并进来，不等活做完。
#[test]
fn rule_5_words_left_for_later_join_once_the_work_begins() {
    let mut stage = Stage::default();
    stage.text(1);
    assert_eq!(stage.says(2), []);
    stage.text(3);
    let join = Action::Join { round: 1, id: 2 };
    assert_eq!(stage.step(1, Step::Working), [join]);
    assert_eq!(stage.step(1, Step::Working), []);
}

#[test]
fn rule_5_words_that_missed_the_round_stay_new_and_its_old_lines_are_void() {
    let mut stage = Stage::default();
    stage.says(1);
    stage.step(1, Step::Working);
    stage.says(2);
    assert_eq!(stage.wrote(1, 1, "没听到那句话。"), []);
    assert_eq!(stage.step(1, Step::Ended), []);
    let missed = Step::Joined {
        id: 2,
        joined: false,
    };
    let next = open_with(2, &[2], true, &[]);
    assert_eq!(stage.step(1, missed), [answered(1), next]);
}

#[test]
fn rule_5_work_nobody_in_charge_asked_for_ends_after_120_s() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.after(5_000);
    stage.step(1, Step::Working);
    assert_eq!(stage.after(119_999), []);
    assert_eq!(stage.wrote(1, 1, "还在查。"), [say(1, 1)]);
    assert_eq!(stage.after(1), [interrupt(1)]);
    assert_eq!(stage.wrote(1, 2, "晚了。"), []);
    assert_eq!(stage.read(1, 1), [answered(1)]);
}

#[test]
fn rule_5_the_owners_work_has_no_limit_also_when_the_words_came_later() {
    let mut stage = Stage::default();
    stage.says(1);
    stage.step(1, Step::Working);
    assert_eq!(stage.after(600_000), []);

    let mut stage = Stage::default();
    stage.text(1);
    stage.step(1, Step::Working);
    stage.after(60_000);
    stage.on(Event::Voice { voice: 9 });
    stage.on(Event::Hush { voice: 9 });
    stage.on(heard(9, 2));
    assert_eq!(stage.after(600_000), []);
}
