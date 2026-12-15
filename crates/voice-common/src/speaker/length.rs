//! 一段音频多长（施工 LV-12）：和放的时候用同一个解码器。

use std::io::Cursor;

use rodio::{Decoder, Source};

use super::PlayError;

/// 一段音频多长（毫秒，施工 LV-12）：用 [`super::Speaker::play`] 同一个解码器（mp3、wav）从头解到尾数采样，所以这里能解的
/// 就是放得出来的。
///
/// # Errors
///
/// 读不出来（不是 mp3、wav，或者坏了）。
pub fn duration_ms(audio: &[u8]) -> Result<u64, PlayError> {
    let decoder = Decoder::try_from(Cursor::new(audio.to_vec()))
        .map_err(|error| PlayError::BadAudio(format!("The audio cannot be read: {error}.")))?;
    let (channels, rate) = (
        u64::from(decoder.channels().get()),
        u64::from(decoder.sample_rate().get()),
    );
    let samples = u64::try_from(decoder.count()).unwrap_or(u64::MAX);
    Ok(samples.saturating_mul(1000) / channels.max(1) / rate.max(1))
}
