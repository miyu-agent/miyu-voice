//! 通知的标题和正文，照人的语言（`zh`、`ja`，别的用英语）。

use super::{Notice, Step};

/// 回答在通知里最多留几个字：长的留后面这些，跟着她说到哪儿。
const REPLY_CHARS: usize = 200;

/// 标题和正文，照人的语言（`zh`、`ja`，别的用英语）；`name` 是她的名字（人格的）。
#[must_use]
pub fn text(notice: &Notice, language: &str, name: &str) -> (String, String) {
    let pick = |zh: &str, ja: &str, en: &str| -> String {
        match language {
            "zh" => zh,
            "ja" => ja,
            _ => en,
        }
        .to_string()
    };
    match notice {
        Notice::Listening => (
            pick("在听", "聞いています", "Listening"),
            pick("说吧", "どうぞ", "Go ahead"),
        ),
        // 开着、结束了都只说这一句，不教怎么说、怎么结束、怎么再开始（施工 VO-51，项目主人 12-02）。
        Notice::ConversationOn => (pick("对话开着", "会話中", "Conversation on"), String::new()),
        Notice::ConversationOff => (
            pick("对话结束", "会話を終了しました", "Conversation ended"),
            String::new(),
        ),
        Notice::Heard(heard) => (
            pick("在想…", "考えています…", "Thinking…"),
            format!("{}{heard}", pick("你：", "あなた：", "You: ")),
        ),
        Notice::NotHeard => (
            pick("没听清", "聞き取れませんでした", "Didn't catch that"),
            pick("再说一次", "もう一度どうぞ", "Say it again"),
        ),
        Notice::Reply { text, done } => (
            if *done {
                name.to_string()
            } else {
                match language {
                    "zh" => format!("{name} 在说…"),
                    "ja" => format!("{name} が話しています…"),
                    _ => format!("{name} is speaking…"),
                }
            },
            tail(text, REPLY_CHARS),
        ),
        Notice::Trouble(step, why) | Notice::OutOfCredit(step, why) => {
            let out_of_credit = matches!(notice, Notice::OutOfCredit(..));
            let title = match step {
                // 余额或额度用完了（施工 VL-1）：标题直说是哪一样的余额不足，人知道去哪充值。
                Step::Speech if out_of_credit => pick(
                    "朗读余额不足",
                    "読み上げの残高が足りません",
                    "Out of credit for speech",
                ),
                Step::Recognition if out_of_credit => pick(
                    "语音识别余额不足",
                    "音声認識の残高が足りません",
                    "Out of credit for speech recognition",
                ),
                Step::Model if out_of_credit => pick(
                    "对话模型余额不足",
                    "対話モデルの残高が足りません",
                    "Out of credit for the chat model",
                ),
                Step::Microphone => pick(
                    "麦克风打不开",
                    "マイクを開けません",
                    "Can't open the microphone",
                ),
                Step::Recognition => pick("认不了字", "文字にできません", "Can't recognize speech"),
                Step::Sending => match language {
                    "zh" => format!("交不给{name}"),
                    "ja" => format!("{name} に届きません"),
                    _ => format!("Can't reach {name}"),
                },
                Step::Speech => pick("念不出来", "読み上げできません", "Can't speak"),
                Step::Model => match language {
                    "zh" => format!("{name} 答不上来"),
                    "ja" => format!("{name} が答えられません"),
                    _ => format!("{name} can't answer"),
                },
            };
            let body = if *step == Step::Speech {
                format!(
                    "{why}\n{}",
                    pick(
                        "这一轮的回答看通知和各个界面",
                        "この回答は通知と各画面で見られます",
                        "Read this reply in the notification or any Miyu window",
                    )
                )
            } else {
                why.clone()
            };
            (title, body)
        }
    }
}

/// 长的留最后 `chars` 个字，前面写省略号。
pub(super) fn tail(text: &str, chars: usize) -> String {
    let count = text.chars().count();
    if count <= chars {
        return text.to_string();
    }
    let kept: String = text.chars().skip(count - chars).collect();
    format!("…{kept}")
}
