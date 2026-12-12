# VL-1 余额用完告诉人，清单写明主人和会话列表的组名

2026-12-11。跟核心的 VL-1（场所会话列进会话列表、扩展发通知、总线出错码 `quota`）。核心那一步的施工单在核心仓库
`internal/construction/VL-1-场所会话进列表和扩展通知.md`，「别人要跟的」一节点到了语音包。

## 一、为什么

- 核心 VL-1 拿掉了写死的 `voice:owner`，改成照清单 `[connection] owner` 认主人。语音助手的清单不写这一格，钉到这一版核心以后
  `voice:owner` 就是外人，语音会话关进沙盒。
- 核心 VL-1 让清单写了 `[connection] sessions` 的包的场所会话列进本机会话列表。语音助手不写，语音会话在终端、网页里还是看不到。
- 余额用完时，朗读、语音输入都回 `engine_failed`，调的一方分不出是「要去充值」还是「出了别的错」；人只在语音助手的通知里看到
  一句原话。核心 VL-1 给总线的 `stt`、`tts`、`stt.engine`、`tts.engine` 加了出错码 `quota`，给扩展加了 `notice.post`。
- 语音助手的通知在 Linux 上每一条都换掉上一条：出错的那一条马上被下一条「在听」换掉，人看不到为什么。
- 她这一轮答不了（模型请求出错，这一轮以 `error` 结束）时，语音助手什么都不说，人只听到她不出声。

## 二、改了什么

- `voice-assistant` 的清单：`[connection] owner = "voice:owner"`（和程序替主人说话用的 `conversation::OWNER` 是同一个号，测试对着查），
  `sessions = { en = "Voice assistant", zh = "语音助手", ja = "音声アシスタント" }`，`[package] miyu` 改成 `2026.12.1`。
- `voice_common::refusal::quota`：总线方法回的 `quota`，核心转成 `method_failed`、原因码在 `data.code`，照它认。
- `say`：
  - 引擎的错多一种 `EngineError::Quota`（出错码 `quota`），原因照旧写对方说的。
  - 内置的几家：任何一家回 HTTP 402；OpenAI 那种 429 带 `error.type` 或 `error.code` 是 `insufficient_quota`、`credit_balance_exhausted`；
    MiniMax 的 `status_code` 是 1008（余额不足）、2053（点数不够）。只是来得太快的 429、MiniMax 套餐 5 小时窗口用满（2056、2067）
    不算，等一会儿就好。
  - 社区引擎回 `quota` 的原样交 `quota`，不包成 `engine_failed`。
  - 合成回 `quota` 时另开线程调 `notice.post {"key": "software/say/quota", "fields": {"engine": <引擎的名字>}}`，不等回应，发不成只记
    一行；调的一方照旧拿到 `quota`。那一句在 `package/say/human/{en,zh,ja}.json` 的 `said.quota`（中文「余额不足：{engine}」；界面在前面写包名，2026-12-12 主人照推荐去掉了句子里重复的「朗读」）。
    引擎的名字：内置的照 `data/engines.json`、社区引擎照 `package.info`，都照核心给的语言。限流（同一句 10 分钟一次）在核心。
  - 清单声明能力 `notify`，`[package] miyu` 改成 `2026.12.1`；发版的包里带上 `human/`（`release.yml`）。
- `voice-input`：社区引擎回 `quota` 的原样交 `quota`。不发通知：通知要再开一份 `human/`、声明 `notify`、改发版流程，而语音输入的
  调用方（语音助手、头）已经按 `quota` 自己说，两处都发会重复。
- `voice-assistant`：
  - 新的 `failure` 模块：`Failure`（原因、是不是余额用完）把 `tts`、`stt` 的错变成通知，`quota` 的弹 `Notice::OutOfCredit`，标题直说
    「朗读余额不足」「语音识别余额不足」。
  - `TurnFailure`：记下这一轮最后一次 `model.called` 的 `error`（`class`、`message`），`turn.ended` 的 `reason` 是 `error` 时弹一条
    「<名字> 答不上来」，`class` 是 `quota` 的弹「对话模型余额不足」，正文是供应商说的原因。后来又请求成功的、被打断的不弹。
  - 通知：出错的（`Trouble`、`OutOfCredit`）在 Linux 上单独弹一条，不换掉一路进度的那一条，也不被下一条换掉（`notify::Slot`）。
    Windows、macOS 本来每条都新弹，不变。通知的话挪进 `notify/words.rs`，`notify.rs` 留弹的那一套。

## 三、验收

- 新测试：`refusal::tests::quota_is_read_from_the_code_the_program_gave`；`say` 的 `http::tests::out_of_credit_answers_are_quota`、
  `other_refusals_stay_engine_failed`，`minimax::tests::out_of_balance_is_quota`，`community::tests::an_engine_out_of_credit_stays_quota`，
  `notice::tests` 三个（三种语言都有那一句、清单声明 `notify`、假核心里社区引擎回 `quota` 时 `tts.synthesize` 回 `quota` 并且发了
  `notice.post`）；`voice-input` 的 `service::tests::an_engine_out_of_credit_stays_quota`；`voice-assistant` 的
  `failure::tests` 两个、`notify::tests::out_of_credit_says_which_balance_ran_out`、`an_error_notice_is_not_replaced_by_the_next_one`、
  `manifest::tests::the_manifest_names_the_owner_and_the_session_group`。
- 先写测试、只加空壳（照旧的行为）时这 13 个全红，改完全绿。
- fmt、clippy `-D warnings`、doc、全部测试、许可证、行数都过。
- 真机：要等核心 VL-1 发版（2026.12.1）。用 DeepSeek 引擎、余额为零的密钥念一句：调的一方拿到 `quota`，头弹「朗读」包的通知
  「朗读：余额不足：DeepSeek 功能全家桶」，10 分钟内再念不再弹；语音助手弹「朗读余额不足」，下一条「在听」不把它换掉。

## 四、还没做的

- MiMo 的 Token Plan 额度用完回 429，文档只写了「Too Many Requests」，分不出是太快还是用完，没算 `quota`。
- 语音输入不发通知（见上）。要的话照 `say` 的做法加。
