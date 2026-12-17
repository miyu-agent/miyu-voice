//! 口头让它停（施工 LV-47 乙）：麦克风这一头认出来的一句是不是让它停的说法。
//!
//! 这句话去掉标点和空白以后不超过 [`CHARS_MAX`] 个字（整句的字母都是英文字母的，按词数，不超过 [`WORDS_MAX`] 个词），并且
//! 含清单里任何一个说法。英文不分大小写，按整词比（`stop it` 不认 `stop item`）；中文、日文照识别出来的原样比（不做繁简
//! 转换）。

/// 中文的说法。
pub const ZH: [&str; 11] = [
    "闭嘴",
    "住口",
    "别说了",
    "不要说了",
    "先别说",
    "别讲了",
    "不要讲了",
    "停一下",
    "停一停",
    "安静一下",
    "安静点",
];
/// 英文的说法。
pub const EN: [&str; 5] = ["shut up", "stop talking", "be quiet", "stop it", "hold on"];
/// 日文的说法。
pub const JA: [&str; 4] = ["黙って", "静かに", "ストップ", "しゃべらないで"];
/// 去掉标点和空白以后最多几个字。
pub const CHARS_MAX: usize = 12;
/// 全是英文字母的一句最多几个词。
pub const WORDS_MAX: usize = 6;

/// `text` 是不是让它停的说法。
#[must_use]
pub fn is_hush(text: &str) -> bool {
    let kept: String = text
        .chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    let words: Vec<String> = text
        .split(|ch: char| !ch.is_alphanumeric() && ch != '\'')
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect();
    let english = text
        .chars()
        .filter(|ch| ch.is_alphabetic())
        .all(|ch| ch.is_ascii_alphabetic());
    let short = if english {
        words.len() <= WORDS_MAX
    } else {
        kept.chars().count() <= CHARS_MAX
    };
    if !short || kept.is_empty() {
        return false;
    }
    let spaced = format!(" {} ", words.join(" "));
    ZH.iter()
        .chain(JA.iter())
        .any(|phrase| kept.contains(phrase))
        || EN
            .iter()
            .any(|phrase| spaced.contains(&format!(" {phrase} ")))
}

#[cfg(test)]
mod tests;
