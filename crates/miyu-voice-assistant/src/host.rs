//! 新的对话引擎的宿主（施工 LV-55：原来是不发布的试用包的程序，搬进语音助手，试用包删了）。把引擎（`voice-engine`）接上真的核心
//! （`desk`）、总线上的识别和合成（`parts`）、本机的音箱和麦克风（`capture`，语音助手平常自己收音，只有端到端测试的录音由这里喂）。

mod capture;
mod desk;
mod engine;
pub mod enroll;
pub mod home;
mod journal;
mod known;
mod mic;
mod model;
mod models;
mod notify;
mod parts;
mod people;
pub mod round;
pub mod service;
mod settings;
mod turns;
pub mod words;
mod writing;

pub use desk::Hitch;
pub use mic::{MicState, MicStatus};
