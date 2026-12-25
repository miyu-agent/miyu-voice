//! 按读音比名字（施工 LV-91；同「对谁说」那个库里原来的一份，拆掉它以后只剩这里）。

use std::borrow::Cow;

use super::{COMMON, RUN_MAX, closeness, named, sounds, syllables, topics};

fn units(text: &str) -> Vec<String> {
    syllables(text, 512)
        .into_iter()
        .map(Cow::into_owned)
        .collect()
}

fn close(spoken: &str, written: &str) -> f32 {
    closeness(&syllables(spoken, 512), &syllables(written, 64), 4)
}

#[test]
fn homophones_line_up() {
    assert_eq!(
        units("这游戏叫什么"),
        ["zhe", "you", "xi", "jiao", "shen", "me"]
    );
    // 「叫」和「教」不带声调是同一个音节；说的话多出来的「名字啊」不影响，占比按文字那一条算。
    assert!(
        (close("这游戏教什么名字啊", "这游戏叫什么") - 1.0).abs() < 1e-6,
        "{}",
        close("这游戏教什么名字啊", "这游戏叫什么")
    );
}

#[test]
fn lines_that_sound_different_do_not_match() {
    let ratio = close("今天天气怎么样", "这游戏叫什么");
    assert!(ratio < 0.8, "{ratio}");
    // 六个音节里只对上「游戏」两个。
    let ratio = close("我们玩游戏吧", "这游戏好玩吗");
    assert!(ratio < 0.8, "{ratio}");
}

#[test]
fn short_posts_must_appear_whole_and_in_a_row() {
    // 不到 4 个音节：整个连续出现才算。
    assert!((close("好的呀，那就这样", "好的") - 1.0).abs() < 1e-6);
    // 「好」「的」都在，但是中间隔了一个字：按最长公共子序列是 100%，按连续出现是 0。
    assert!(close("好吧的确是", "好的") < 0.8);
    assert!(close("你好", "好的") < 0.8);
    // 刚好 4 个音节的按最长公共子序列：隔开出现也算。
    assert!((close("现在开始我们游戏吧", "开始游戏") - 1.0).abs() < 1e-6);
}

#[test]
fn letters_and_digits_count_as_one_unit_each() {
    assert_eq!(units("iPhone 15 Pro!"), ["iphone", "15", "pro"]);
    assert_eq!(units("玩GTA5吗"), ["wan", "gta5", "ma"]);
    // 按音节比，不是按字母比：四个单元里只对上两个。按字母算会高得多。
    let ratio = close("我想买 iphone 15", "iPhone 15 Pro Max");
    assert!((ratio - 0.5).abs() < 1e-6, "{ratio}");
}

#[test]
fn the_name_fallback_uses_the_same_comparison() {
    let names = ["小满", "满天星光闪闪"];
    assert!(named("小满你在吗", &names));
    // 同音的字也算叫到了。
    assert!(named("晓满，帮我看看", &names));
    // 「小」「满」都在，但是不连着。
    assert!(!named("小明满意了", &names));
    // 4 个音节以上的名字按最长公共子序列：六个音节对上五个（83%）。
    assert!(named("满天星光闪", &names));
    assert!(!named("满天星", &names));
    let none: [&str; 0] = [];
    assert!(!named("小满", &none));
    assert!(!named("……！！", &names));
    assert!(!named("小满", &["🎮🎮", "！？", ""]));
}

#[test]
fn chinese_emoji_and_punctuation_never_split_inside_a_character() {
    assert!(units("").is_empty());
    assert!(units("！？……，。、“”《》 \n\t").is_empty());
    assert!(units("🎮😀👍🏽").is_empty());
    assert_eq!(units("主播🎮好厉害！！"), ["zhu", "bo", "hao", "li", "hai"]);
    // 别的文字里的字母也当成字母，转小写，连成一个单元。
    assert_eq!(units("ÉCOLE かな"), ["école", "かな"]);
    // 一段字母、数字再长也只留 RUN_MAX 个字，音节数不超过上限。
    let long = "a".repeat(10_000);
    let one = units(&long);
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].chars().count(), RUN_MAX);
    assert_eq!(syllables(&"好".repeat(1_000), 64).len(), 64);
    // 全是标点、表情符号的文字不和任何话相近，空的话也不和任何文字相近。
    assert!(close("随便说点什么", "！！！") < 0.8);
    assert!(close("", "好的") < 0.8);
    assert!(close("😀", "😀") < 0.8);
}

#[test]
fn a_name_is_found_by_its_sound_in_what_was_read() {
    let read = |line: &str, name: &str| sounds(line).contains(&sounds(name));
    assert!(read("谢谢小明送的花！", "小明"));
    assert!(read("谢谢晓鸣。", "🎮小明~"), "同音的字也算念到了");
    assert!(read("谢谢 ABC 07 的礼物", "abc-07"));
    assert!(!read("谢谢小王。", "小明"));
    // 音节两边都隔开：「xian」不是「xi an」，「abc12」里没有「abc」。
    assert!(!read("先生好", "西安"));
    assert!(!read("谢谢 abc12", "abc"));
    assert_eq!(sounds("！？🎮"), "");
    assert_eq!(sounds("小满 GTA5"), " xiao man gta5 ");
}

#[test]
fn two_lines_about_the_same_thing_share_a_topic() {
    let same = |one: &str, other: &str| !topics(one).is_disjoint(&topics(other));
    assert!(same("那个动画能关掉吗", "动画是可以关的，里面有个总开关"));
    assert!(same("字体是不是太小了", "字体小事吧，我觉得还行"));
    // 认成别的字的，读音一样就算；英文词、数字一个就够。
    assert!(same("截图那个工具叫什么", "节图是我自己写的"));
    assert!(same("GTA5好玩吗", "我觉得 gta5 还行"));
    // 只有哪儿都有的字一样。
    assert!(!same("主播这个是什么", "这个主播也不知道是什么"));
    assert!(!same("为什么不用现成的", "为什么会这样"));
    // 一个字一样的、隔着标点的、隔着去掉的字的，都不算。
    assert!(!same("键盘是什么轴的", "反正不是青轴"));
    assert!(!same("好，图多", "好图"));
    assert!(!same("字的体", "字体"));
    assert!(!same("", "") && !same("！？🎮", "！？🎮"));
    let lengths: Vec<usize> = COMMON.split(' ').map(str::len).collect();
    assert!(lengths.is_sorted_by(|one, next| one >= next && *next > 0));
    // 再长的话也只看前面这么多。
    assert!(topics(&"动画".repeat(10_000)).len() <= 2);
}
