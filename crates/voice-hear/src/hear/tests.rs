//! 施工单 LV-1 第四节「验收」第 1 条：用假的人声检测和假的声纹提取（`crate::fake`）。

use crate::fake::{BING, FakeVad, JIA, YI, hear, hearer, join, names, pieces, seconds, voice};
use crate::{Confidence, Config, Embedder, Event, Hearer, RATE, Roster, Who};

#[test]
fn two_people_back_to_back_are_cut_near_the_change() {
    let mut hearer = hearer(&[("甲", JIA), ("乙", YI)]);
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 3.0),
        voice(YI, 3.0),
        voice(0.0, 0.5),
    ]);
    let pieces = pieces(&hear(&mut hearer, &audio, 320));
    assert_eq!(names(&pieces), ["甲", "乙"], "{pieces:?}");
    let cut = seconds(pieces[0].end);
    assert!(
        (cut - 3.5).abs() <= 0.5,
        "cut at {cut} s, the change is at 3.5 s"
    );
    assert_eq!(pieces[0].end, pieces[1].start);
    assert!(
        pieces
            .iter()
            .all(|piece| piece.confidence == Confidence::Sure),
        "{pieces:?}"
    );
}

#[test]
fn jia_yi_jia_two_seconds_each_make_three_pieces() {
    let mut hearer = hearer(&[("甲", JIA), ("乙", YI)]);
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 2.0),
        voice(YI, 2.0),
        voice(JIA, 2.0),
        voice(0.0, 0.5),
    ]);
    let pieces = pieces(&hear(&mut hearer, &audio, 320));
    assert_eq!(names(&pieces), ["甲", "乙", "甲"], "{pieces:?}");
    for (piece, change) in pieces.iter().zip([2.5, 4.5]) {
        let cut = seconds(piece.end);
        assert!(
            (cut - change).abs() <= 0.5,
            "cut at {cut} s, the change is at {change} s"
        );
    }
}

#[test]
fn a_short_sound_right_after_jia_follows_jia_and_a_late_one_is_unsure() {
    // 甲说 2 秒，停 0.3 秒，0.3 秒的短声：沿用甲，「可能」。
    let mut close = hearer(&[("甲", JIA), ("乙", YI)]);
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 2.0),
        voice(0.0, 0.3),
        voice(YI, 0.3),
        voice(0.0, 0.5),
    ]);
    let near = pieces(&hear(&mut close, &audio, 320));
    assert_eq!(names(&near), ["甲", "甲"], "{near:?}");
    assert_eq!(near[0].confidence, Confidence::Sure);
    assert_eq!(near[1].confidence, Confidence::Likely);
    assert_eq!(near[1].similarity, None, "too short to embed");
    // 隔了 2 秒才出现的：不确定。
    let mut late = hearer(&[("甲", JIA), ("乙", YI)]);
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 2.0),
        voice(0.0, 2.0),
        voice(YI, 0.3),
        voice(0.0, 0.5),
    ]);
    let far = pieces(&hear(&mut late, &audio, 320));
    assert_eq!(names(&far), ["甲", "?"], "{far:?}");
    assert_eq!(far[1].confidence, Confidence::Unsure);
}

#[test]
fn a_stranger_needs_more_than_two_seconds_to_become_a_new_person() {
    // 1 秒的陌生声音：不确定，不新开人。
    let mut short = hearer(&[("甲", JIA)]);
    let audio = join(&[voice(0.0, 0.5), voice(BING, 1.0), voice(0.0, 0.5)]);
    let one = pieces(&hear(&mut short, &audio, 320));
    assert_eq!(names(&one), ["?"], "{one:?}");
    assert_eq!(one[0].confidence, Confidence::Unsure);
    assert_eq!(short.roster().len(), 1);
    // 2.5 秒的：新开一个人。
    let mut long = hearer(&[("甲", JIA)]);
    let audio = join(&[voice(0.0, 0.5), voice(BING, 2.5), voice(0.0, 0.5)]);
    let two = pieces(&hear(&mut long, &audio, 320));
    assert_eq!(two.len(), 1, "{two:?}");
    assert_eq!(two[0].speaker, Some(Who::Auto(1)));
    assert!(two[0].new_speaker);
    assert_eq!(long.roster().len(), 2);
    // 之后再出现，认得出是他。
    let again = pieces(&hear(
        &mut long,
        &join(&[voice(BING, 1.0), voice(0.0, 0.5)]),
        320,
    ));
    assert_eq!(again[0].speaker, Some(Who::Auto(1)), "{again:?}");
    assert!(!again[0].new_speaker);
}

#[test]
fn sixty_seconds_without_a_pause_are_force_cut_and_the_buffer_stays_bounded() {
    let mut hearer = hearer(&[("甲", JIA)]);
    let config = Config::default();
    let limit = config.max_talk + 2 * config.hop;
    let audio = join(&[voice(0.0, 0.5), voice(JIA, 60.0)]);
    let mut before_finish = Vec::new();
    let mut most = 0;
    for part in audio.chunks(320) {
        before_finish.extend(hearer.feed(part));
        most = most.max(hearer.buffered());
        assert!(
            hearer.windows_held() <= 4,
            "{} windows held",
            hearer.windows_held()
        );
    }
    assert!(most <= limit, "held {most} samples, the limit is {limit}");
    // 30 秒到了就切出去，不等这个区间说完。
    let early = pieces(&before_finish);
    assert!(!early.is_empty(), "nothing came out before the end");
    let mut all = before_finish.clone();
    all.extend(hearer.finish());
    let all = pieces(&all);
    assert!(all.len() >= 2, "{all:?}");
    assert!(
        all.iter().all(|piece| piece.audio.len() <= config.max_talk),
        "{all:?}"
    );
    let onsets = before_finish
        .iter()
        .filter(|event| matches!(event, Event::Onset { .. }))
        .count();
    assert_eq!(onsets, 1, "one talk, one onset");
    assert!(
        !before_finish
            .iter()
            .any(|event| matches!(event, Event::Quiet { .. }))
    );
}

/// 多长的一声算开口：默认 0.3 秒（施工 LV-62；假的检测按 512 个采样一块算，短的那一声凑整以后也不到）。短一点的一声不报，满了当场报，不等说完。
#[test]
fn a_voice_counts_as_somebody_speaking_after_three_tenths_of_a_second() {
    let onsets = |events: &[Event]| {
        let is_onset = |event: &&Event| matches!(event, Event::Onset { .. });
        events.iter().filter(is_onset).count()
    };
    let mut short = hearer(&[("甲", JIA)]);
    let blip = hear(
        &mut short,
        &join(&[voice(0.0, 0.5), voice(JIA, 0.24), voice(0.0, 0.5)]),
        160,
    );
    assert_eq!(onsets(&blip), 0, "{blip:?}");
    let mut long = hearer(&[("甲", JIA)]);
    assert_eq!(onsets(&long.feed(&voice(0.0, 0.5))), 0);
    let mut told = None;
    for (n, part) in voice(JIA, 1.0).chunks(160).enumerate() {
        if onsets(&long.feed(part)) == 1 {
            assert_eq!(told, None, "只报一次");
            told = Some((n + 1) * 10);
        }
    }
    assert_eq!(told, Some(300), "说了几毫秒报的");
}

#[test]
fn one_sample_or_one_second_at_a_time_hears_the_same() {
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 2.0),
        voice(YI, 2.0),
        voice(JIA, 2.0),
        voice(0.0, 0.3),
        voice(YI, 0.3),
        voice(0.0, 2.0),
        voice(BING, 2.5),
        voice(0.0, 0.5),
    ]);
    let by_sample = hear(&mut hearer(&[("甲", JIA), ("乙", YI)]), &audio, 1);
    let by_second = hear(&mut hearer(&[("甲", JIA), ("乙", YI)]), &audio, RATE);
    assert!(pieces(&by_sample).len() >= 5, "{by_sample:?}");
    assert_eq!(by_sample, by_second);
}

#[test]
fn chinese_names_do_not_break_anything() {
    let long: String = "主播的名字特别长".repeat(10);
    let mut hearer = hearer(&[("甲（主播）🎙", JIA), (&long, YI)]);
    let names_in_roster: Vec<String> = hearer
        .roster()
        .people()
        .iter()
        .map(|person| person.who.to_string())
        .collect();
    assert_eq!(names_in_roster[0], "甲（主播）🎙");
    assert_eq!(names_in_roster[1].chars().count(), crate::roster::NAME_MAX);
    let audio = join(&[
        voice(0.0, 0.5),
        voice(JIA, 2.0),
        voice(YI, 2.0),
        voice(0.0, 0.5),
    ]);
    let heard = pieces(&hear(&mut hearer, &audio, 320));
    assert_eq!(
        names(&heard),
        ["甲（主播）🎙".to_string(), names_in_roster[1].clone()]
    );
    assert!(format!("{heard:?}").contains("甲（主播）🎙"));
    // 把一段声音加进名字是中文的人的声纹。
    let who = Who::Named("甲（主播）🎙".to_string());
    assert!(hearer.learn(&who, &voice(JIA, 1.0)));
    assert_eq!(hearer.roster().people()[0].seen, 2);
}

/// 不管交什么都交回同一个向量的声纹提取：试把握程度的几档门槛。
struct Fixed(Vec<f32>);

impl Embedder for Fixed {
    fn embed(&mut self, _samples: &[f32]) -> Option<Vec<f32>> {
        Some(self.0.clone())
    }
}

/// 和第一个坐标轴的相似度是 `first`、和第二个是 `second` 的向量。
fn toward(first: f32, second: f32) -> Vec<f32> {
    vec![
        first,
        second,
        (1.0 - first * first - second * second).max(0.0).sqrt(),
    ]
}

fn confidence_of(people: usize, voice_of_piece: Vec<f32>) -> (Option<Who>, Confidence) {
    let mut roster = Roster::new();
    for (name, axis) in [("甲", [1.0, 0.0, 0.0]), ("乙", [0.0, 1.0, 0.0])]
        .iter()
        .take(people)
    {
        assert!(roster.enroll(name, axis));
    }
    let mut hearer = Hearer::new(
        FakeVad::default(),
        Fixed(voice_of_piece),
        Config::default(),
        roster,
    );
    let audio = join(&[voice(0.0, 0.5), voice(JIA, 1.0), voice(0.0, 0.5)]);
    let mut events: Vec<Event> = hearer.feed(&audio);
    events.extend(hearer.finish());
    let heard = pieces(&events);
    assert_eq!(heard.len(), 1, "{heard:?}");
    (heard[0].speaker.clone(), heard[0].confidence)
}

#[test]
fn confidence_follows_the_thresholds_in_the_work_order() {
    let jia = Some(Who::Named("甲".to_string()));
    // 只认识一个人：只看相似度。
    assert_eq!(
        confidence_of(1, toward(0.6, 0.0)),
        (jia.clone(), Confidence::Sure)
    );
    // 两个人：0.60 对 0.50，领先不到 0.15。
    assert_eq!(
        confidence_of(2, toward(0.6, 0.5)),
        (jia.clone(), Confidence::Likely)
    );
    assert_eq!(
        confidence_of(2, toward(0.72, 0.5)),
        (jia.clone(), Confidence::Sure)
    );
    assert_eq!(
        confidence_of(2, toward(0.45, 0.0)),
        (jia, Confidence::Likely)
    );
    // 低于 0.40、1 秒不够新开人：不确定。
    assert_eq!(
        confidence_of(2, toward(0.3, 0.1)),
        (None, Confidence::Unsure)
    );
}

/// 能分出很多人的假声纹：幅度乘 100 取整是第几个坐标轴（0.10 是第 10 个），一段里各轴的采样数就是向量。
struct Many;

impl Embedder for Many {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "幅度在 0 到 1 之间"
    )]
    fn embed(&mut self, samples: &[f32]) -> Option<Vec<f32>> {
        let mut voice = vec![0.0; 101];
        for sample in samples.iter().filter(|s| s.abs() > 0.05) {
            voice[((sample.abs() * 100.0).round() as usize).min(100)] += 1.0;
        }
        voice.iter().any(|x| *x > 0.0).then_some(voice)
    }
}

/// 第 `n` 个陌生人（从 1 起）的声音：幅度 0.09 + 0.01 n。
#[expect(clippy::cast_precision_loss, reason = "n 不大")]
fn stranger(n: usize, seconds: f32) -> Vec<f32> {
    voice(0.09 + 0.01 * n as f32, seconds)
}

fn autos(hearer: &Hearer<FakeVad, Many>) -> Vec<Who> {
    hearer
        .roster()
        .people()
        .iter()
        .filter(|person| matches!(person.who, Who::Auto(_)))
        .map(|person| person.who.clone())
        .collect()
}

#[test]
fn at_most_sixteen_people_are_opened_and_the_least_recent_one_goes() {
    let config = Config::default();
    let fresh = || {
        let mut roster = Roster::new();
        let mut enrolled = vec![0.0; 101];
        enrolled[90] = 1.0;
        assert!(roster.enroll("主播", &enrolled));
        Hearer::new(FakeVad::default(), Many, Config::default(), roster)
    };
    let meet = |hearer: &mut Hearer<FakeVad, Many>, n: usize, seconds: f32| {
        hear(hearer, &join(&[stranger(n, seconds), voice(0.0, 1.0)]), 320)
    };
    // 连着来 20 个陌生人：自动归出来的人不超过 16 个，留下的是最新的 16 个，登记的人还在。
    let mut hearer = fresh();
    for n in 1..=20 {
        let heard = pieces(&meet(&mut hearer, n, 2.5));
        assert_eq!(
            heard[0].speaker,
            Some(Who::Auto(u32::try_from(n).unwrap_or(0)))
        );
        assert!(autos(&hearer).len() <= config.auto_max);
    }
    let mut kept = autos(&hearer);
    kept.sort_by_key(ToString::to_string);
    let mut newest: Vec<Who> = (5..=20).map(Who::Auto).collect();
    newest.sort_by_key(ToString::to_string);
    assert_eq!(kept, newest);
    assert_eq!(
        hearer.roster().people()[0].who,
        Who::Named("主播".to_string())
    );
    assert_eq!(hearer.roster().len(), 17);
    // 丢的是最久没有出现的，不是最早开的：#1 中途又出现过，就丢 #2。
    let mut hearer = fresh();
    for n in 1..=16 {
        meet(&mut hearer, n, 2.5);
    }
    let again = pieces(&meet(&mut hearer, 1, 1.0));
    assert_eq!(again[0].speaker, Some(Who::Auto(1)));
    meet(&mut hearer, 17, 2.5);
    let kept = autos(&hearer);
    assert!(
        kept.contains(&Who::Auto(1)) && kept.contains(&Who::Auto(17)),
        "{kept:?}"
    );
    assert!(!kept.contains(&Who::Auto(2)), "{kept:?}");
    assert_eq!(kept.len(), config.auto_max);
}

mod silent;
