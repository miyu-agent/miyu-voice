//! 按读音比：两边都转成不带声调的拼音音节序列再比。
//!
//! 汉字用 `pinyin` 转成拼音（不带声调，多音字取最常用的读法）；字母和数字（包括别的文字里的字母）转小写以后，连着的
//! 一整段当一个单元；标点、空白、表情符号都丢掉。文字那一条有 [`Config::short_post`] 个音节以上时，算它和说的那句话的
//! 最长公共子序列占它的多少；不到的，必须整个连续地出现在说的那句话里。

use std::borrow::Cow;

use pinyin::ToPinyin;

use crate::Config;

/// 一个音节：汉字的拼音（静态的字符串），或者一段字母、数字。
pub(crate) type Syllable = Cow<'static, str>;

/// 一段字母、数字最多留多少个字：再长的后面截掉，免得一个单元无限长。
const RUN_MAX: usize = 64;

/// 把文字转成音节序列，最多 `limit` 个。
pub(crate) fn syllables(text: &str, limit: usize) -> Vec<Syllable> {
    let mut units: Vec<Syllable> = Vec::new();
    let mut run = String::new();
    let mut run_chars = 0;
    for ch in text.chars() {
        if units.len() >= limit {
            break;
        }
        if let Some(pinyin) = ch.to_pinyin() {
            flush(&mut run, &mut run_chars, &mut units);
            units.push(Cow::Borrowed(pinyin.plain()));
        } else if ch.is_alphanumeric() {
            for lower in ch.to_lowercase() {
                if run_chars < RUN_MAX {
                    run.push(lower);
                    run_chars += 1;
                }
            }
        } else {
            flush(&mut run, &mut run_chars, &mut units);
        }
    }
    flush(&mut run, &mut run_chars, &mut units);
    units.truncate(limit);
    units
}

/// 攒着的一段字母、数字收成一个单元。
fn flush(run: &mut String, run_chars: &mut usize, units: &mut Vec<Syllable>) {
    if !run.is_empty() {
        units.push(Cow::Owned(std::mem::take(run)));
    }
    *run_chars = 0;
}

/// `written`（文字那一条）和 `spoken`（说的那句话）有多相近：不到 `short` 个音节的，整个连续出现记 1、否则记 0；
/// 其余的是最长公共子序列占 `written` 的多少。`written` 是空的记 0（全是标点、表情符号的文字不和任何话相近）。
pub(crate) fn closeness(spoken: &[Syllable], written: &[Syllable], short: usize) -> f32 {
    if written.is_empty() {
        return 0.0;
    }
    if written.len() < short {
        let found = spoken
            .windows(written.len())
            .any(|window| window == written);
        return if found { 1.0 } else { 0.0 };
    }
    ratio(common(spoken, written), written.len())
}

/// 最长公共子序列有多长（按音节算）。只留一行，占的内存和 `written` 一样长。
fn common(spoken: &[Syllable], written: &[Syllable]) -> usize {
    let mut row = vec![0_usize; written.len() + 1];
    for said in spoken {
        let mut diagonal = 0;
        for (column, wrote) in written.iter().enumerate() {
            let above = row[column + 1];
            row[column + 1] = if said == wrote {
                diagonal + 1
            } else {
                above.max(row[column])
            };
            diagonal = above;
        }
    }
    row[written.len()]
}

#[expect(clippy::cast_precision_loss, reason = "音节数最多几百")]
fn ratio(part: usize, whole: usize) -> f32 {
    part as f32 / whole as f32
}

/// 按文字找名字的兜底：`text` 里有没有叫到 `names` 里的某一个，比法同读音相近（名字当成文字那一条，用默认的
/// [`Config::short_post`]、[`Config::resemble`]）。
///
/// 只在没有声音上的名字检测时用：声音上的检测不依赖识别出来的字，同音、识别错了也能听出来；按文字比要等识别完，
/// 并且只能对上读音。名字是调用者交进来的，库里不写死任何名字；全是标点、表情符号的名字永远叫不到。
#[must_use]
pub fn named<S: AsRef<str>>(text: &str, names: &[S]) -> bool {
    let config = Config::default();
    let spoken = syllables(text, crate::SPOKEN_SYLLABLES);
    names.iter().any(|name| {
        let written = syllables(name.as_ref(), crate::POST_SYLLABLES);
        closeness(&spoken, &written, config.short_post) >= config.resemble
    })
}

#[cfg(test)]
mod tests;
