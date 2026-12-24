//! 按读音比：两边都转成不带声调的拼音音节序列再比。
//!
//! 汉字用 `pinyin` 转成拼音（不带声调，多音字取最常用的读法）；字母和数字（包括别的文字里的字母）转小写以后，连着的
//! 一整段当一个单元；标点、空白、表情符号都丢掉。名字有 `SHORT` 个音节以上时，算它和说的那句话的最长公共子序列占它的多少；
//! 不到的，必须整个连续地出现在说的那句话里。

use std::borrow::Cow;

use pinyin::ToPinyin;

/// 名字不到这么多个音节的，要整个连续地出现才算叫到。
const SHORT: usize = 4;
/// 名字有 [`SHORT`] 个音节以上的，对上它的多少才算叫到。
const RESEMBLE: f32 = 0.80;
/// 说的一句话最多比多少个音节：再长的只比前面这么多。
const SPOKEN_MAX: usize = 512;
/// 一个名字最多留多少个音节：再长的只比前面这么多。
const NAME_MAX: usize = 64;

/// 一个音节：汉字的拼音（静态的字符串），或者一段字母、数字。
type Syllable = Cow<'static, str>;

/// 一段字母、数字最多留多少个字：再长的后面截掉，免得一个单元无限长。
const RUN_MAX: usize = 64;

/// 把文字转成音节序列，最多 `limit` 个。
fn syllables(text: &str, limit: usize) -> Vec<Syllable> {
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

/// `written`（名字）和 `spoken`（说的那句话）有多相近：不到 `short` 个音节的，整个连续出现记 1、否则记 0；其余的是最长公共
/// 子序列占 `written` 的多少。`written` 是空的记 0（全是标点、表情符号的名字不和任何话相近）。
fn closeness(spoken: &[Syllable], written: &[Syllable], short: usize) -> f32 {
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

/// `text` 里有没有叫到 `names` 里的某一个，按读音比：识别常把名字写成别的字。
///
/// 名字是调用者交进来的，库里不写死任何名字；全是标点、表情符号的名字永远叫不到。
#[must_use]
pub fn named<S: AsRef<str>>(text: &str, names: &[S]) -> bool {
    let spoken = syllables(text, SPOKEN_MAX);
    names.iter().any(|name| {
        let written = syllables(name.as_ref(), NAME_MAX);
        closeness(&spoken, &written, SHORT) >= RESEMBLE
    })
}

/// `text` 的读音，写成一串：付费的名字和念出来的句子都先换成它，再交给「什么时候说」（`voice-turn`），那里逐字比就是按读音比。
///
/// 每个音节两边都隔开，不会从别的音节中间对上；没有一个音节的（全是标点、表情符号）是空的，这样的名字不要交，它和什么都对得上。
#[must_use]
pub fn sounds(text: &str) -> String {
    let mut out = String::new();
    for one in syllables(text, SPOKEN_MAX) {
        if out.is_empty() {
            out.push(' ');
        }
        out.push_str(&one);
        out.push(' ');
    }
    out
}

#[cfg(test)]
mod tests;
