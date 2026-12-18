//! 施工 LV-12：取回朗读工具交出的语音（带会话），用音箱放的那个解码器量时长；取不回、解不了的交回原因码。施工 LV-12 丙：
//! 交给合成以前的清理去掉星号和表情符号，清理完是空的不念。

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use miyu_ext::{Core, Extension, FakeCore};
use serde_json::{Map, Value, json};

use super::{fetch_voice, speakable};

/// 测试里自己编 base64（试用包不为测试加依赖）。
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, byte)| n | (u32::from(*byte) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(
                    TABLE[usize::try_from((n >> (18 - 6 * i)) & 63).unwrap()],
                ));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// 假核心：`blob.get` 交回 `bytes`（不带会话的回 `unknown_blob`，同实测），记下参数。
fn rig(bytes: Option<Vec<u8>>) -> (FakeCore, Core, Arc<Mutex<Vec<Value>>>) {
    let mut ext = Extension::new("t", "0");
    let (ready, client) = mpsc::channel::<Core>();
    let ready = Mutex::new(ready);
    ext.ready(move |core| {
        let _ = ready.lock().unwrap().send(core.clone());
    });
    let fake = FakeCore::start(ext, Map::new());
    let core = client.recv_timeout(Duration::from_secs(10)).unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    fake.answer("blob.get", move |params| {
        seen.lock().unwrap().push(params.clone());
        let Some(bytes) = bytes.as_ref().filter(|_| params["session"] == "s1") else {
            return Err(
                json!({"code": -32010, "message": "no", "data": {"reason": "unknown_blob"}}),
            );
        };
        let offset = usize::try_from(params["offset"].as_u64().unwrap_or(0)).unwrap();
        let length = usize::try_from(params["length"].as_u64().unwrap_or(0)).unwrap();
        let end = bytes.len().min(offset + length);
        Ok(json!({"data": base64(&bytes[offset.min(end)..end]), "size": bytes.len()}))
    });
    (fake, core, asked)
}

/// 第 2 条：wav 取回来（带会话），时长照解出来的算。
#[test]
fn a_wav_voice_is_fetched_through_the_session_and_measured() {
    let wav = voice_common::audio::write_wav(&vec![0.2; 16_000 * 9 / 5], 16_000);
    let (_fake, core, asked) = rig(Some(wav.clone()));
    let clip = fetch_voice(&core, "s1", "sha256:x").unwrap();
    assert_eq!((clip.duration, clip.audio), (1_800, wav));
    assert!(
        asked
            .lock()
            .unwrap()
            .iter()
            .all(|params| params["session"] == "s1")
    );
}

/// 第 6 条：取不回的 `no_blob`，解不了的 `bad_audio`（例如 ogg：只认 mp3、wav），没有声音的 `empty_audio`。
#[test]
fn unreadable_voices_give_a_code() {
    let (_fake, core, _) = rig(None);
    assert_eq!(
        fetch_voice(&core, "s1", "sha256:x").unwrap_err().0,
        "no_blob"
    );
    let (_fake, core, _) = rig(Some(b"OggS\0\x02not really a stream".to_vec()));
    assert_eq!(
        fetch_voice(&core, "s1", "sha256:x").unwrap_err().0,
        "bad_audio"
    );
    let empty = voice_common::audio::write_wav(&[], 16_000);
    let (_fake, core, _) = rig(Some(empty));
    let reason = fetch_voice(&core, "s1", "sha256:x").unwrap_err().0;
    assert!(reason == "empty_audio" || reason == "bad_audio", "{reason}");
}

/// 丙：打了码的名字和表情符号交给合成以前去掉；整句只有表情符号的不念。
#[test]
fn stars_and_emoji_are_cleaned_before_synthesis() {
    let said = speakable("谢谢百***和ア***的小礼物🐸").unwrap();
    assert!(!said.contains('*'), "{said}");
    assert!(!said.contains('🐸'), "{said}");
    assert!(said.contains("谢谢百") && said.contains("小礼物"), "{said}");
    let plane = speakable("走了✈️").unwrap();
    assert!(!plane.contains('✈'), "{plane}");
    assert_eq!(speakable("🐸✈️"), None);
}

mod links;
