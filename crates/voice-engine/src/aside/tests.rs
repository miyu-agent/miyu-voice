//! 施工 LV-21 甲：去括号的规则。例子里有中文、全角括号、表情符号结尾的（按字符处理，不按字节切）。

use super::{has_words, strip};

fn stripped(text: &str) -> Option<String> {
    strip(text)
}

#[test]
fn a_whole_aside_leaves_nothing_to_say() {
    let rest = stripped("（不插话。）");
    assert_eq!(rest.as_deref(), Some(""));
    assert!(!has_words(""));
    let rest = stripped("（这次就不插话了，先听着。）");
    assert_eq!(rest.as_deref(), Some(""));
    // 剩下的只有标点、空白、表情符号：也没有要念的字。
    let rest = stripped("（笑）……😀");
    assert_eq!(rest.as_deref(), Some("……😀"));
    assert!(!rest.as_deref().is_some_and(has_words));
    let rest = stripped("(silent) ");
    assert_eq!(rest.as_deref(), Some(""));
}

#[test]
fn the_rest_outside_the_brackets_is_kept() {
    assert_eq!(
        stripped("（笑）弹幕挺热闹啊。").as_deref(),
        Some("弹幕挺热闹啊。")
    );
    assert_eq!(
        stripped("这个(也就是那个)可以").as_deref(),
        Some("这个可以")
    );
    assert_eq!(
        stripped("好的（小声）就这样😀").as_deref(),
        Some("好的就这样😀")
    );
    assert_eq!(
        stripped("Hello (aside) world").as_deref(),
        Some("Hello world")
    );
    // 两对、全角半角各一对。
    assert_eq!(
        stripped("（笑）一(停顿)二（叹气）。").as_deref(),
        Some("一二。")
    );
    for rest in [
        "弹幕挺热闹啊。",
        "这个可以",
        "Hello world",
        "一二。",
        "かな",
    ] {
        assert!(has_words(rest), "{rest}");
    }
}

#[test]
fn unpaired_brackets_stay_as_they_are() {
    assert_eq!(stripped("他说（没说完"), None);
    assert_eq!(stripped("没开头）的😀"), None);
    assert_eq!(stripped("半角(没合上"), None);
    // 全角开、半角收不算一对。
    assert_eq!(stripped("（混着)的"), None);
    assert_eq!(stripped("没有括号的一句😀"), None);
    assert_eq!(stripped(""), None);
    // 一对之外多出来的那个照样留着。
    assert_eq!(
        stripped("（笑）他说（没说完").as_deref(),
        Some("他说（没说完")
    );
}

#[test]
fn nested_brackets_are_not_followed() {
    // 不嵌套：外面那个开括号往后先碰到同一种的开括号，不算一对，原样留着；里面的一对去掉。
    assert_eq!(stripped("（外（里）面）尾").as_deref(), Some("（外面）尾"));
    // 不同种的可以套着：外面的全角一对整个去掉。
    assert_eq!(stripped("（外(里)面）尾😀").as_deref(), Some("尾😀"));
}

#[test]
fn letters_digits_and_kana_are_words_and_marks_are_not() {
    assert!(has_words("a"));
    assert!(has_words("3"));
    assert!(has_words("汉"));
    assert!(has_words("カ"));
    assert!(!has_words("。，！？…—「」 \n"));
    assert!(!has_words("😀🎉"));
}

#[test]
fn long_text_with_many_unpaired_brackets_is_handled_by_character() {
    let text = "（".repeat(3_000) + "字）😀";
    // 只有最里面的「（字）」是一对。
    assert_eq!(stripped(&text), Some("（".repeat(2_999) + "😀"));
}
