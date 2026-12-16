use super::{Roster, Who, cosine};

#[test]
fn rank_reports_a_runner_up_only_when_there_are_two_people() {
    let mut roster = Roster::new();
    assert!(roster.rank(&[1.0, 0.0]).is_none());
    assert!(roster.enroll("主播", &[1.0, 0.0]));
    let one = roster.rank(&[0.6, 0.8]).expect("one person");
    assert_eq!(one.best, 0);
    assert!((one.score - 0.6).abs() < 1e-6);
    assert_eq!(one.runner_up, None);
    assert!(roster.enroll("嘉宾", &[0.0, 1.0]));
    let two = roster.rank(&[0.6, 0.8]).expect("two people");
    assert_eq!(two.best, 1, "嘉宾 is closer");
    assert!((two.score - 0.8).abs() < 1e-6);
    assert!((two.runner_up.expect("runner-up") - 0.6).abs() < 1e-6);
}

/// 施工 LV-33：改名、忘掉都不动声纹和下标；改成别人已经用的名字不改，没有这个人的不改。
#[test]
fn rename_and_forget_keep_the_voice_and_the_place() {
    let mut roster = Roster::new();
    assert!(roster.enroll("老王", &[1.0, 0.0]));
    assert!(roster.enroll("小林", &[0.0, 1.0]));
    assert!(roster.rename("老王", "王哥"));
    assert!(!roster.rename("王哥", "小林"), "重名的不改");
    assert!(!roster.rename("没有这个人", "阿青"));
    assert_eq!(roster.people()[0].who, Who::Named("王哥".to_string()));
    assert_eq!(roster.people()[0].voice, [1.0, 0.0]);
    assert!(roster.forget("小林"));
    assert!(!roster.forget("小林"));
    assert_eq!(roster.people()[1].who, Who::Auto(1));
    assert_eq!(roster.people()[1].voice, [0.0, 1.0]);
    // 自动新开的人接着往后编号。
    assert_eq!(roster.open(&[0.6, 0.8], 16), Some(Who::Auto(2)));
}

#[test]
fn add_voice_moves_the_average_and_counts_how_many_times() {
    let mut roster = Roster::new();
    let who = roster.open(&[1.0, 0.0], 16).expect("opened");
    assert_eq!(who, Who::Auto(1));
    assert!(roster.add_voice(&who, &[0.0, 1.0]));
    let person = &roster.people()[0];
    assert_eq!(person.seen, 2);
    // 两次一样重：落在正中间。
    assert!(
        (cosine(&person.voice, &[1.0, 1.0]) - 1.0).abs() < 1e-6,
        "{:?}",
        person.voice
    );
    // 没有这个人、长度对不上的不收。
    assert!(!roster.add_voice(&Who::Named("没有这个人".to_string()), &[1.0, 0.0]));
    assert!(!roster.add_voice(&who, &[1.0, 0.0, 0.0]));
    assert!(!roster.enroll("零向量", &[0.0, 0.0]));
}
