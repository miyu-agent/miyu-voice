use voice_common::chime::Chime;

use super::{Moment, sound};

/// 施工 VO-51（项目主人 12-02）：一场对话结束时不响（原来响下沉的一声 `Chime::Off`）；叫醒、开始听的那一声照旧。
#[test]
fn only_waking_chimes_and_the_end_is_silent() {
    assert_eq!(sound(Moment::Woken), Some(Chime::Wake));
    assert_eq!(sound(Moment::Ended), None);
}
