//! 读 16 kHz 单声道、16 位 PCM 的 wav：头很简单，自己读，不为它加依赖。

/// 读出来的采样（-1～1）。
pub fn read(bytes: &[u8]) -> Result<Vec<f32>, String> {
    if bytes.len() < 12 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err("not a RIFF/WAVE file".to_string());
    }
    let mut at = 12;
    let mut format: Option<(u16, u16, u32, u16)> = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = u32::from_le_bytes([bytes[at + 4], bytes[at + 5], bytes[at + 6], bytes[at + 7]]);
        let size = usize::try_from(size).map_err(|_| "chunk too large".to_string())?;
        let body_start = at + 8;
        let body_end = body_start.saturating_add(size).min(bytes.len());
        let body = &bytes[body_start..body_end];
        match id {
            b"fmt " if body.len() >= 16 => {
                let word = |i: usize| u16::from_le_bytes([body[i], body[i + 1]]);
                let rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                format = Some((word(0), word(2), rate, word(14)));
            }
            b"data" => {
                let Some((tag, channels, rate, bits)) = format else {
                    return Err("data chunk before fmt chunk".to_string());
                };
                // 1 是 PCM，0xFFFE 是扩展格式（里面同样是 PCM 时也照读）。
                if !(tag == 1 || tag == 0xFFFE) || channels != 1 || rate != 16_000 || bits != 16 {
                    return Err(format!(
                        "need 16 kHz mono 16-bit PCM, got format {tag}, {channels} channels, {rate} Hz, {bits} bits"
                    ));
                }
                return Ok(body
                    .chunks_exact(2)
                    .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32_768.0)
                    .collect());
            }
            _ => {}
        }
        // 块的长度是奇数时后面垫一个字节。
        at = body_start.saturating_add(size).saturating_add(size % 2);
    }
    Err("no data chunk".to_string())
}
