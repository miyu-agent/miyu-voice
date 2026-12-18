//! 对话开始、结束时响哪一声（设计 20 第九节第 2 步）：叫醒了（唤醒词、`miyu listen` 开了对话）响上扬的一声；对话结束不响
//! （施工 VO-51，项目主人 12-02，原来响下沉的一声 `Chime::Off`），结束只弹「对话结束」的通知。场景里（例如直播）一声都不响
//! （施工 LV-59，项目主人定：直播会话不能有提示音）。

use voice_common::chime::{self, Chime};
use voice_common::speaker::Speaker;

/// 什么时候。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moment {
    /// 叫醒了：唤醒词、`miyu listen` 开了对话。
    Woken,
    /// 对话结束了：自己结束的、AI 结束的、`miyu listen off` 关的。
    Ended,
}

/// 这时响哪一声，不响的是 `None`；`in_scene` 是在场景里。
#[must_use]
pub fn sound(moment: Moment, in_scene: bool) -> Option<Chime> {
    match moment {
        _ if in_scene => None,
        Moment::Woken => Some(Chime::Wake),
        Moment::Ended => None,
    }
}

/// 照 [`sound`] 放（另开线程，马上回）。
pub fn play(speaker: &Speaker, moment: Moment, in_scene: bool) {
    if let Some(chime) = sound(moment, in_scene) {
        chime::play(speaker, chime);
    }
}

#[cfg(test)]
mod tests;
