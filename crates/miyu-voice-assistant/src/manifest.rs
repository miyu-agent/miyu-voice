//! 清单（`package/voice-assistant/package.toml`）的检查，只有测试：配置页引用朗读的音色、语速、每个人格的音色
//! （施工 VO-51，核心 PK-11 的 `from`），装的时候核心才查得出写错了，这里先在测试里查。
#[cfg(test)]
mod tests;
