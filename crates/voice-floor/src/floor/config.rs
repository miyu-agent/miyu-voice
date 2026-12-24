//! 场控的配置：施工单 LV-3 第三节的每一个数，加上施工单没有给、开工时定的几个（文档里写明）。时间都是毫秒。

/// 一个范围（毫秒，两头都算）：间隔在里面随机取。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// 最短。
    pub min: u64,
    /// 最长。
    pub max: u64,
}

/// 场控的所有时限和范围。默认值是开工前定的，不为了某个测试去改。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloorConfig {
    /// 「聊得正热」看最近多久：10 秒。
    pub hot: u64,
    /// 付费的文字在聊得正热时最多等多久：20 秒。这个上限只压过「聊得正热」，不压过 [`FloorConfig::settle`]。
    pub paid_wait: u64,
    /// 由文字引起的轮（付费的、点名的、普通的单位，以及补上名字的）要开始，最近一次人声结束到现在至少过了多久：1.5 秒。
    /// 从来没有过人声时这一条算满足。人对 AI 说话、不确定的语音、安静了很久不受它管。
    pub settle: u64,
    /// 一个普通的文字单位要离 AI 上次说完多久才开始：4 秒（换会话时可以换，施工 LV-17；施工 LV-36 起只管普通的单位，点名的
    /// 不看它）。
    pub plain_after: u64,
    /// 普通的文字交来以后先让主播一步（施工 LV-70）：过了多久才请宿主写：4 秒（没有量过）。付费的、点名的不等。
    pub give_way: u64,
    /// 等着请的普通的文字，交来超过多久就不回了（施工 LV-70）：60 秒（没有量过）。
    pub plain_keep: u64,
    /// 等着请的普通的文字最多留几条，超过丢最早的（施工 LV-70）：6（没有量过）。
    pub plain_max: usize,
    /// 一条普通的文字请了以后、播出去以前因为有人说话最多收回几次（施工 LV-70）：2，再有一次就不回了。
    pub recall_max: u32,
    /// 普通的、点名的一轮被人声打断、留着，超过多久还没轮到接着说就作废（施工 LV-70）：20 秒（没有量过）。
    pub park_keep: u64,
    /// 不确定是对谁说的语音：人声结束以后要空多久：2 秒。
    pub unsure_after: u64,
    /// 不确定是对谁说的语音：主动时两次之间至少隔多久：20 秒。
    pub unsure_every: u64,
    /// 不确定是对谁说的语音：保守时两次之间至少隔多久：60 秒。
    pub unsure_every_cautious: u64,
    /// 安静了很久：主动时多久：40 秒。
    pub silence: u64,
    /// 安静了很久：保守时多久：90 秒。
    pub silence_cautious: u64,
    /// 「它选择不说」以后最短间隔翻倍，最多翻到多久：5 分钟。什么时候恢复见 `start.rs`（施工 LV-73：回文字的一轮说了话不恢
    /// 复）。
    pub silent_cap: u64,
    /// 回应刚对它说完话的人：200 到 600 毫秒。
    pub reply: Span,
    /// AI 说完一轮，接着开始另一轮说的第一句：1000 到 2500 毫秒。
    pub next_round: Span,
    /// 上一轮连续说了多久以上算长：15 秒。
    pub long_round: u64,
    /// 上一轮说得长时：2000 到 4000 毫秒。
    pub after_long: Span,
    /// 这一次人声区间里攒够多少毫秒的人声就停下、打断（停着的时候不算）：800 毫秒（2026-12-15 定，施工 LV-6；LV-3 到 LV-6
    /// 第一轮是 700 毫秒，容不下 Silero 拖长了约 0.18 秒的半秒左右的一声）。
    pub cut_after: u64,
    /// 被人声打断、留着的轮（施工 LV-47）等打断它的那句话的结果最多等多久：从那一次人声结束算，默认 3000 毫秒；到了还没有
    /// 当成不是对 AI 说的。请宿主写普通的文字以前，等最近那次人声的结果也最多等这么久（施工 LV-70）。
    pub resume_wait: u64,
    /// 人对 AI 说话开的一轮的头一句，等最近那次人声的话认出来最多多久：从人声结束算，默认 1200 毫秒（施工 LV-83：接着又说的一句
    /// 要在它开口以前赶上）。
    pub merge_wait: u64,
    /// 还没出声的一轮扣着、问后端怎么接，后端多久没有说就当没扣（施工 LV-83）：只防事情在路上丢了。
    pub merge_lost: u64,
    /// 并进去以后扣着的，后端多久没有说还要不要就作废（施工 LV-83）：默认 10 分钟，也只防事情在路上丢了。
    pub merge_keep: u64,
    /// 被打断以后再开的一轮（施工 LV-76）自己又被打断，最多连着开几次：默认 2。
    pub cut_max: u32,
    /// 人一开口就停下的那一句（施工 LV-62），这一次人声结束时没攒够 `cut_after`（短的一声）：人声结束以后过多久从这一句的
    /// 开头接着播：默认 300 毫秒。
    pub after_short: u64,
    /// 正在播的这一句剩下不到多久就让它播完：500 毫秒。
    pub nearly_done: u64,
    /// AI 在准备时人声持续超过多久，准备好的句子过期：8 秒。
    pub hold_voice: u64,
    /// 准备好的句子等不到空档，从交来算起多久过期：8 秒。
    pub expire: u64,
    /// 「让它停」以后多久不开始普通的文字单位、不确定、安静了很久：30 秒。
    pub hush: u64,
    /// 一轮多久没有任何事件就当作结束：60 秒（施工单要求写进配置的超时）。
    pub round_idle: u64,
    /// 不确定是对谁说的语音，人声结束以后多久还算数：10 秒。施工单没有给这个数，是 LV-3 开工时定的。
    pub unsure_keep: u64,
    /// 播放那一头一直不报播完时，按时长再多等多久就当作播完：5 秒。施工单没有给这个数，是 LV-3 开工时定的。
    pub play_grace: u64,
}

impl Default for FloorConfig {
    fn default() -> FloorConfig {
        FloorConfig {
            hot: 10_000,
            paid_wait: 20_000,
            settle: 1_500,
            plain_after: 4_000,
            give_way: 4_000,
            plain_keep: 60_000,
            plain_max: 6,
            recall_max: 2,
            park_keep: 20_000,
            unsure_after: 2_000,
            unsure_every: 20_000,
            unsure_every_cautious: 60_000,
            silence: 40_000,
            silence_cautious: 90_000,
            silent_cap: 300_000,
            reply: Span { min: 200, max: 600 },
            next_round: Span {
                min: 1_000,
                max: 2_500,
            },
            long_round: 15_000,
            after_long: Span {
                min: 2_000,
                max: 4_000,
            },
            cut_after: 800,
            resume_wait: 3_000,
            merge_wait: 1_200,
            merge_lost: 5_000,
            merge_keep: 600_000,
            cut_max: 2,
            after_short: 300,
            nearly_done: 500,
            hold_voice: 8_000,
            expire: 8_000,
            hush: 30_000,
            round_idle: 60_000,
            unsure_keep: 10_000,
            play_grace: 5_000,
        }
    }
}
