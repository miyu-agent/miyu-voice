//! 施工 LV-47 乙：口头让它停的说法。

use super::{EN, JA, ZH, is_hush};

#[test]
fn each_language_is_recognised_with_punctuation_and_case_ignored() {
    assert!(is_hush("闭嘴！"));
    assert!(is_hush("你先别说了，"));
    assert!(is_hush("Shut up."));
    assert!(is_hush("OK, stop talking please"));
    assert!(is_hush("ちょっと静かに。"));
    assert!(is_hush("ストップ"));
    for phrase in ZH.iter().chain(EN.iter()).chain(JA.iter()) {
        assert!(is_hush(phrase), "{phrase}");
    }
}

#[test]
fn long_sentences_and_other_words_are_not() {
    // 去掉标点 13 个字、12 个字。
    assert!(!is_hush("我觉得你应该先别说了，然后听"));
    assert!(is_hush("我觉得你应该先别说了，然后"));
    // 英文 7 个词。
    assert!(!is_hush("could you please stop talking for now"));
    assert!(is_hush("could you please stop talking now"));
    assert!(!is_hush("stop item"));
    assert!(!is_hush("今天天气不错"));
    assert!(!is_hush(""));
    assert!(!is_hush("。。。"));
}
