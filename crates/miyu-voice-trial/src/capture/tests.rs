use voice_common::audio::write_wav;

use super::check_format;

/// 一个 16 位 PCM 的 wav 头（`channels` 个声道、`rate` 赫兹），后面跟 4 个字节的数据。
fn header(channels: u16, rate: u32) -> Vec<u8> {
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend(40u32.to_le_bytes());
    wav.extend(b"WAVE");
    // 一个别的块在 fmt 前面：要跳过去（奇数长度补一个字节）。
    wav.extend(b"LIST");
    wav.extend(3u32.to_le_bytes());
    wav.extend([1, 2, 3, 0]);
    wav.extend(b"fmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(channels.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2 * u32::from(channels)).to_le_bytes());
    wav.extend((2 * channels).to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(4u32.to_le_bytes());
    wav.extend([0, 0, 0, 0]);
    wav
}

#[test]
fn only_16_khz_mono_is_fed() {
    assert_eq!(check_format(&write_wav(&[0.0; 100], 16_000)), Ok(()));
    assert_eq!(check_format(&header(1, 16_000)), Ok(()));
    assert!(
        check_format(&header(2, 16_000))
            .unwrap_err()
            .contains("2 channel")
    );
    assert!(
        check_format(&header(1, 48_000))
            .unwrap_err()
            .contains("48000 Hz")
    );
    assert!(check_format(&write_wav(&[0.0; 100], 44_100)).is_err());
    assert!(check_format(b"not a wav at all").is_err());
    assert!(check_format(&header(1, 16_000)[..30]).is_err());
}
