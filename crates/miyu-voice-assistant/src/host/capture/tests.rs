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

/// 施工 LV-6：看到记号以后，从下一块起把第二段叠进喂的声音里，只叠一次；放完的地方是静音。
#[test]
fn the_second_part_is_mixed_in_from_the_block_after_the_cue_and_only_once() {
    use super::{BLOCK, Feeder, TestMic};
    let mic = TestMic {
        main: vec![0.1; BLOCK * 3],
        after: Some((vec![0.2; BLOCK + 10], "cue".into())),
    };
    let mut feeder = Feeder::new(mic);
    let level = |block: &[f32]| {
        assert_eq!(block.len(), BLOCK);
        (block[0], block[BLOCK - 1])
    };
    assert_eq!(level(&feeder.next_block()), (0.1, 0.1));
    assert!(feeder.cue().is_some());
    feeder.cued();
    assert!(
        feeder.cue().is_none(),
        "the cue is looked at until it is seen"
    );
    let close = |a: f32, b: f32| (a - b).abs() < 1e-6;
    let (head, tail) = level(&feeder.next_block());
    assert!(close(head, 0.3) && close(tail, 0.3), "{head} {tail}");
    // 第二段剩下的 10 个采样叠在喂的文件的最后一块上。
    let block = feeder.next_block();
    assert!(close(block[0], 0.3) && close(block[9], 0.3) && close(block[10], 0.1));
    // 都完了是静音；再看到记号也不再叠。
    assert_eq!(level(&feeder.next_block()), (0.0, 0.0));
    feeder.cued();
    assert_eq!(level(&feeder.next_block()), (0.0, 0.0));
}

/// 第二段和记号文件只设了一个：报错，不悄悄地喂。
#[test]
fn the_second_part_needs_both_variables() {
    for (after, cue) in [(Some("a.wav"), None), (None, Some("cue"))] {
        let error = super::TestMic::open("missing.wav", after, cue)
            .err()
            .unwrap();
        assert!(error.contains("set both"), "{error}");
    }
}
