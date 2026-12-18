use voice_common::chime::Chime;

use super::{Moment, sound};

/// 施工 VO-51（项目主人 12-02）：一场对话结束时不响（原来响下沉的一声 `Chime::Off`）；叫醒、开始听的那一声照旧。
#[test]
fn only_waking_chimes_and_the_end_is_silent() {
    assert_eq!(sound(Moment::Woken, false), Some(Chime::Wake));
    assert_eq!(sound(Moment::Ended, false), None);
}

/// 施工 LV-59：场景里（直播）一声都不响，叫醒的那一声也不响。
#[test]
fn nothing_chimes_in_a_scene() {
    assert_eq!(sound(Moment::Woken, true), None);
    assert_eq!(sound(Moment::Ended, true), None);
}
