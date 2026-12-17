//! 这个包的模型（施工 LV-5 第二节丁）：人声检测 Silero VAD、声纹 wespeaker 的 `zh_cnceleb_resnet34`。头一次启动时下到这个包的
//! 缓存目录，照钉死的 SHA-256 校验过才用（仓库规矩第 5 条，[`voice_common::download`]）。识别不在这里：交总线上的 `stt`。

use std::path::{Path, PathBuf};

use voice_common::download;

/// 人声检测模型的目录名、文件名、地址、SHA-256：同语音助手（`crates/miyu-voice-assistant/src/models.rs`）。
const VAD_NAME: &str = "silero-vad";
const VAD_FILE: &str = "silero_vad.onnx";
const VAD_URL: &str =
    "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx";
const VAD_SHA256: &str = "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6";

/// 声纹模型的目录名、文件名。
const SPEAKER_NAME: &str = "wespeaker-zh-cnceleb-resnet34";
const SPEAKER_FILE: &str = "wespeaker_zh_cnceleb_resnet34.onnx";
/// 声纹模型的地址：sherpa-onnx 官方发布 `speaker-recongition-models`（发布名的拼写就是这样）。
const SPEAKER_URL: &str = "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/wespeaker_zh_cnceleb_resnet34.onnx";
/// SHA-256：2026-12-15 从实验目录里 LV-1 下好的那一份算出来（26,534,402 字节）；那次存下的发布页列表里这个文件的大小、
/// `digest` 都和它一样。
const SPEAKER_SHA256: &str = "1a1de78b9c4a5c2d1c652a39edcb664381dc1a7d9ac86eb93dd1a83c8b24a4b4";

/// 缓存目录里的两样模型。
#[derive(Debug, Clone)]
pub struct Models {
    cache: PathBuf,
}

impl Models {
    /// `cache` 是这个包的缓存目录（`MIYU_CACHE_DIR`）。
    #[must_use]
    pub fn in_cache(cache: &Path) -> Models {
        Models {
            cache: cache.to_path_buf(),
        }
    }

    /// 没下好的下好。
    ///
    /// # Errors
    ///
    /// 连不上、校验对不上、写不进缓存目录。
    pub fn ensure(&self) -> Result<(), String> {
        for (name, file, url, sha) in [
            (VAD_NAME, VAD_FILE, VAD_URL, VAD_SHA256),
            (SPEAKER_NAME, SPEAKER_FILE, SPEAKER_URL, SPEAKER_SHA256),
        ] {
            let dir = self.cache.join(name);
            if download::ready(&dir, &[file]) {
                continue;
            }
            eprintln!("miyu-voice-assistant: downloading {url}");
            let body = download::fetch(url)?;
            download::install_file(body, sha, &dir, file, |_| {})
                .map_err(|error| format!("{file}: {error}"))?;
        }
        Ok(())
    }

    /// 人声检测模型。
    #[must_use]
    pub fn vad(&self) -> PathBuf {
        self.cache.join(VAD_NAME).join(VAD_FILE)
    }

    /// 声纹模型。
    #[must_use]
    pub fn speaker(&self) -> PathBuf {
        self.cache.join(SPEAKER_NAME).join(SPEAKER_FILE)
    }
}
