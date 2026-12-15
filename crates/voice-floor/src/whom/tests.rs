//! 施工单 LV-2 第四节第 1 条：六条规则、先后、开关自动关、接话的时限、交替说话、上限、中文和表情符号。
//! AI 的名字在这里随便起（「小满」），库里不写死任何名字。

use crate::{Basis, Config, Input, Post, Reply, Source, To, Utterance, Verdict, Whom};

fn whom() -> Whom {
    Whom::new(Config::default())
}

/// 说了一句：`speaker` 在 `start`～`end` 毫秒说了 `text`，把握够，没叫名字。
fn say(speaker: &str, start: u64, end: u64, text: Option<&str>) -> Utterance {
    Utterance {
        speaker: speaker.to_string(),
        confident: true,
        start,
        end,
        text: text.map(str::to_string),
        named: false,
        source: Source::Room,
    }
}

fn post(id: &str, from: &str, text: &str, at: u64) -> Input {
    Input::Post(Post {
        from: from.to_string(),
        text: text.to_string(),
        at,
        id: id.to_string(),
    })
}

fn reply(to: Option<&str>, at: u64, question: bool) -> Input {
    Input::Reply(Reply {
        to: to.map(str::to_string),
        at,
        question,
    })
}

fn judge(whom: &mut Whom, utterance: Utterance) -> Verdict {
    whom.feed(Input::Utterance(utterance))
        .expect("an utterance gets a verdict")
}

fn to(whom: &mut Whom, utterance: Utterance) -> To {
    judge(whom, utterance).to
}

fn to_post(id: &str, from: &str) -> To {
    To::Post {
        id: id.to_string(),
        from: from.to_string(),
    }
}

#[test]
fn rule_1_the_switch_sends_everything_to_the_ai() {
    let mut whom = whom();
    whom.feed(Input::Address { on: true, at: 0 });
    let mut unsure = say("?", 1_000, 2_000, Some("随便说点什么"));
    unsure.confident = false;
    let verdict = judge(&mut whom, unsure);
    assert_eq!((verdict.to, verdict.basis), (To::Ai, Basis::Address));
}

#[test]
fn rule_2_hearing_the_name_sends_it_to_the_ai() {
    let mut whom = whom();
    let mut called = say("甲", 1_000, 2_000, Some("小满，今天几号"));
    called.named = true;
    let verdict = judge(&mut whom, called);
    assert_eq!((verdict.to, verdict.basis), (To::Ai, Basis::Name));
}

#[test]
fn rule_3_answering_the_ai_counts_within_eight_or_fifteen_seconds() {
    let case = |question: bool, start: u64, speaker: &str| {
        let mut whom = whom();
        whom.feed(reply(Some("甲"), 10_000, question));
        judge(&mut whom, say(speaker, start, start + 1_000, None))
    };
    // 不是问句：8 秒以内。
    let verdict = case(false, 18_000, "甲");
    assert_eq!(verdict.to, To::Ai);
    assert_eq!(
        verdict.basis,
        Basis::Reply {
            question: false,
            lone: false
        }
    );
    assert_eq!(case(false, 18_001, "甲").to, To::Unsure);
    // 问句：15 秒以内。
    assert_eq!(case(true, 25_000, "甲").to, To::Ai);
    assert_eq!(case(true, 25_001, "甲").to, To::Unsure);
    // AI 是对甲说的，乙接话不算。
    assert_eq!(case(false, 11_000, "乙").to, To::Unsure);
    // 把握不够的不知道是不是甲。
    let mut whom = whom();
    whom.feed(reply(Some("甲"), 10_000, false));
    let mut unsure = say("甲", 11_000, 12_000, None);
    unsure.confident = false;
    assert_eq!(to(&mut whom, unsure), To::Unsure);
}

#[test]
fn rule_3_without_a_target_only_counts_when_one_voice_was_heard() {
    // 最近 5 分钟只听到过甲：AI 没写明对谁，也算对甲说的。
    let mut alone = whom();
    judge(&mut alone, say("甲", 1_000, 3_000, None));
    alone.feed(reply(None, 10_000, false));
    assert!(!alone.second_voice(12_000));
    let verdict = judge(&mut alone, say("甲", 12_000, 13_000, None));
    assert_eq!(verdict.to, To::Ai);
    assert_eq!(
        verdict.basis,
        Basis::Reply {
            question: false,
            lone: true
        }
    );
    // 5 分钟里还听到过乙：不生效。
    let mut two = whom();
    judge(&mut two, say("乙", 5_000, 6_000, None));
    judge(&mut two, say("甲", 7_000, 8_000, None));
    two.feed(reply(None, 10_000, false));
    assert!(two.second_voice(12_000));
    assert_eq!(to(&mut two, say("甲", 12_000, 13_000, None)), To::Unsure);
    // 乙是 5 分钟以前说的：又只剩甲一个人。
    let mut long_ago = whom();
    judge(&mut long_ago, say("乙", 0, 1_000, None));
    long_ago.feed(reply(None, 400_000, false));
    assert!(!long_ago.second_voice(402_000));
    assert_eq!(to(&mut long_ago, say("甲", 402_000, 403_000, None)), To::Ai);
}

#[test]
fn rule_4_a_post_read_aloud_is_matched_by_sound() {
    let mut whom = whom();
    whom.feed(post("m1", "观众一", "这游戏叫什么", 1_000));
    let verdict = judge(
        &mut whom,
        say("甲", 3_000, 5_000, Some("这游戏教什么名字啊")),
    );
    assert_eq!(verdict.to, to_post("m1", "观众一"));
    assert_eq!(verdict.basis, Basis::Resemble { ratio: 1.0 });
    // 差得多的对不上。
    assert_eq!(
        to(&mut whom, say("甲", 6_000, 7_000, Some("今天天气不错"))),
        To::Unsure
    );
}

#[test]
fn rule_4_picks_the_closest_post_and_then_the_newest() {
    let mut whom = whom();
    whom.feed(post("old", "观众一", "这游戏叫什么", 1_000));
    whom.feed(post("new", "观众二", "这游戏叫什么", 2_000));
    // 更新、但是只对上七分之六（86%）的一条。
    whom.feed(post("newer", "观众三", "这游戏叫什么呢", 3_000));
    let spoken = say("甲", 4_000, 6_000, Some("这游戏教什么名字啊"));
    assert_eq!(to(&mut whom, spoken), to_post("new", "观众二"));
}

#[test]
fn rule_4_posts_older_than_thirty_seconds_are_not_compared() {
    let line = || say("甲", 30_000, 31_000, Some("这游戏教什么名字啊"));
    let mut fresh = whom();
    fresh.feed(post("m1", "观众一", "这游戏叫什么", 1_000));
    assert_eq!(to(&mut fresh, line()), to_post("m1", "观众一"));
    let mut stale = whom();
    stale.feed(post("m1", "观众一", "这游戏叫什么", 999));
    assert_eq!(to(&mut stale, line()), To::Unsure);
    assert_eq!(stale.held_posts(), 0);
    // 先来的是新的、后来的是旧的（乱了序）：旧的那条照样不比。
    let mut shuffled = whom();
    shuffled.feed(post("m2", "观众二", "今天吃什么", 20_000));
    shuffled.feed(post("m1", "观众一", "这游戏叫什么", 999));
    assert_eq!(to(&mut shuffled, line()), To::Unsure);
}

/// 甲、乙轮流说，每句 1 秒，隔 1 秒；`named` 里的那几句叫了名字。交回最后一句的判断。
fn take_turns(speakers: &[&str], named: &[usize]) -> Verdict {
    let mut whom = whom();
    let mut last = None;
    for (index, speaker) in speakers.iter().enumerate() {
        let start = 1_000 + 2_000 * u64::try_from(index).unwrap_or(0);
        let mut line = say(speaker, start, start + 1_000, None);
        line.named = named.contains(&index);
        last = Some(judge(&mut whom, line));
    }
    last.expect("at least one line")
}

#[test]
fn rule_5_two_rounds_of_taking_turns_means_they_talk_to_each_other() {
    // 一个来回半（甲乙甲）：不够。
    assert_eq!(take_turns(&["甲", "乙", "甲"], &[]).to, To::Unsure);
    // 两个来回（甲乙甲乙）：对别的人。
    let verdict = take_turns(&["甲", "乙", "甲", "乙"], &[]);
    assert_eq!(verdict.to, To::Other);
    assert_eq!(
        verdict.basis,
        Basis::Alternation {
            with: "甲".to_string(),
            turns: 4
        }
    );
    // 同一个人连着说的算一段：甲甲乙乙甲还是只有三段。
    assert_eq!(
        take_turns(&["甲", "甲", "乙", "乙", "甲"], &[]).to,
        To::Unsure
    );
    // 中间插进第三个人：从他那里断开。
    assert_eq!(take_turns(&["甲", "丙", "甲", "乙"], &[]).to, To::Unsure);
    // 头一句在 20 秒以前结束：只剩三段。
    let mut whom = whom();
    judge(&mut whom, say("甲", 0, 1_000, None));
    judge(&mut whom, say("乙", 15_000, 16_000, None));
    judge(&mut whom, say("甲", 18_000, 19_000, None));
    assert_eq!(to(&mut whom, say("乙", 20_000, 21_001, None)), To::Unsure);
}

#[test]
fn rule_5_calling_the_name_in_between_breaks_the_turn_taking() {
    assert_eq!(take_turns(&["甲", "乙", "甲", "乙"], &[]).to, To::Other);
    // 第二句（乙）叫了名字：往回数到那里就停，只有两段。
    assert_eq!(take_turns(&["甲", "乙", "甲", "乙"], &[1]).to, To::Unsure);
}

#[test]
fn rule_6_nothing_fits_means_unsure() {
    let mut whom = whom();
    let verdict = judge(&mut whom, say("甲", 1_000, 2_000, None));
    assert_eq!((verdict.to, verdict.basis), (To::Unsure, Basis::Nothing));
}

#[test]
fn earlier_rules_win_over_later_ones() {
    let read_aloud = || say("甲", 3_000, 5_000, Some("这游戏教什么名字啊"));
    let with_post = || {
        let mut whom = whom();
        whom.feed(post("m1", "观众一", "这游戏叫什么", 1_000));
        whom
    };
    // 1 压过 4：开关开着时念了一条文字，仍然是对 AI。
    let mut whom = with_post();
    whom.feed(Input::Address {
        on: true,
        at: 2_000,
    });
    assert_eq!(judge(&mut whom, read_aloud()).basis, Basis::Address);
    // 1 压过 2。
    let mut whom = with_post();
    whom.feed(Input::Address {
        on: true,
        at: 2_000,
    });
    let mut called = read_aloud();
    called.named = true;
    assert_eq!(judge(&mut whom, called.clone()).basis, Basis::Address);
    // 2 压过 3 和 4。
    let mut whom = with_post();
    whom.feed(reply(Some("甲"), 2_000, false));
    assert_eq!(judge(&mut whom, called).basis, Basis::Name);
    // 3 压过 4。
    let mut whom = with_post();
    whom.feed(reply(Some("甲"), 2_000, false));
    assert!(matches!(
        judge(&mut whom, read_aloud()).basis,
        Basis::Reply { .. }
    ));
    // 4 压过 5：甲乙甲乙轮着说，最后一句念的是文字。
    let mut whom = Whom::new(Config::default());
    for (speaker, start) in [("甲", 1_000), ("乙", 3_000), ("甲", 5_000)] {
        judge(&mut whom, say(speaker, start, start + 1_000, None));
    }
    whom.feed(post("m1", "观众一", "这游戏叫什么", 6_500));
    let last = say("乙", 7_000, 8_000, Some("这游戏教什么名字啊"));
    assert_eq!(to(&mut whom, last), to_post("m1", "观众一"));
}

#[test]
fn the_switch_turns_itself_off_after_fifteen_quiet_seconds() {
    let mut whom = whom();
    whom.feed(Input::Address { on: true, at: 0 });
    assert_eq!(to(&mut whom, say("甲", 1_000, 2_000, None)), To::Ai);
    // 从上一句结束起算：14.999 秒没人说话，还开着。
    assert!(whom.addressing(16_999));
    assert_eq!(to(&mut whom, say("甲", 16_999, 18_000, None)), To::Ai);
    // 15 秒没人说话：关了，回到别的规则（这里是读音相近）。
    assert!(!whom.addressing(33_000));
    whom.feed(post("m1", "观众一", "这游戏叫什么", 32_000));
    let line = say("甲", 33_000, 34_000, Some("这游戏教什么名字啊"));
    assert_eq!(to(&mut whom, line), to_post("m1", "观众一"));
    // 关了就是关了，再说话也不会自己开。
    assert_eq!(to(&mut whom, say("甲", 35_000, 36_000, None)), To::Unsure);
    // 打开以后一直没人说话：15 秒后头一句就不算了。
    let mut idle = Whom::new(Config::default());
    idle.feed(Input::Address { on: true, at: 0 });
    assert_eq!(to(&mut idle, say("甲", 15_000, 16_000, None)), To::Unsure);
    // 手动关了：回到别的规则。
    let mut off = Whom::new(Config::default());
    off.feed(Input::Address { on: true, at: 0 });
    off.feed(Input::Address {
        on: false,
        at: 1_000,
    });
    assert_eq!(to(&mut off, say("甲", 2_000, 3_000, None)), To::Unsure);
}

#[test]
fn what_is_kept_stays_bounded() {
    let config = Config::default();
    // 一万条挤在同一个时间：条数的上限。
    let mut crowded = whom();
    for index in 0..10_000 {
        crowded.feed(post(&format!("m{index}"), "观众", "好的好的", 1_000));
        judge(&mut crowded, say("甲", 1_000, 1_000, Some("好的")));
    }
    assert_eq!(crowded.held_posts(), config.posts_max);
    assert_eq!(crowded.held_turns(), config.turns_max);
    // 一秒一条，一万秒：时间的上限。文字留最近 30 秒的 31 条，话留最近 5 分钟的 301 句。
    let mut steady = whom();
    for second in 0..10_000_u64 {
        steady.feed(post(
            &format!("m{second}"),
            "观众",
            "好的好的",
            second * 1_000,
        ));
        judge(&mut steady, say("甲", second * 1_000, second * 1_000, None));
    }
    assert_eq!(steady.held_posts(), 31);
    assert_eq!(steady.held_turns(), 301);
}

#[test]
fn chinese_emoji_and_punctuation_do_not_break_anything() {
    let mut whom = whom();
    let long_id = "名".repeat(100);
    whom.feed(post("！！！", "🎮观众", "！？……", 1_000));
    whom.feed(post("", "", "", 1_000));
    whom.feed(post("😀😀", "観客", "🎮🎮🎮", 1_000));
    whom.feed(post(&long_id, &long_id, "主播🎮好厉害！！", 1_500));
    for text in ["", "！！！？？？", "😀😀😀", "……", "\n\t "] {
        let verdict = judge(&mut whom, say("🎙甲", 2_000, 3_000, Some(text)));
        assert_eq!(verdict.to, To::Unsure, "{text:?}");
    }
    let verdict = judge(&mut whom, say(&long_id, 4_000, 5_000, Some("主播好厉害")));
    let clipped = "名".repeat(crate::ID_MAX);
    assert_eq!(verdict.to, to_post(&clipped, &clipped));
}
