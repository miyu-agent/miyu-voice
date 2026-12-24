# LV-5 试用包：把对话引擎接上真的核心、识别、合成、音箱，在独立的数据根里跑通

> 2026-12-25 起由 LV-91 替下：场控（`voice-floor`）、「对谁说」、宿主的 `writing/` 都已经删掉，下面说到它们的地方不再作数。现在什么时候听、想、说、做，规则写在 `crates/voice-turn/src/lib.rs` 开头。

2026-12-15。接着 LV-4。这一步做一个不发布的软件包 `voice-trial`，用来在语音助手换上新引擎以前试用对话引擎。
验证分两段：这一步只做第一段，用录音文件冒充麦克风、假的模型服务、假的合成服务；第二段（真麦克风、真模型，项目主人在场）不在这一步。

## 一、为什么

LV-1 到 LV-4 的东西只在假的后端上跑过。要知道它接上核心以后能不能用，需要一个真的扩展进程：
把听到的话记进核心的会话、让模型开始一轮、把回答合成并播出来、能被人声压低和打断。

## 二、做什么

### 甲、软件包

- 新的 crate `crates/miyu-voice-trial`，程序名 `miyu-voice-trial`；清单 `package/voice-trial/package.toml`，包编号 `voice-trial`。
- **不发布**：不进任何打包、发版、许可证清单的列表。先查 `xtask/`、`tools/`、CI 的配置里有没有「遍历 `package/` 下所有包」的地方，
  有的话让它跳过这个包，并且列给我。清单里写明这是试用包。
- 依赖 `voice-input`（`stt`）和 `say`（`tts`），只照总线上的名字调，不写它们的包名（仓库规矩第 3 条）。
- 不发任何系统通知，不放任何提示音。

**命令** `miyu talk`：

| 写法 | 作用 |
|---|---|
| `miyu talk` | 「对它说」的开关，按一下开，再按一下关。也可以写 `on`、`off` |
| `miyu talk stop` | 让它停 |
| `miyu talk enroll <名字> [--wav <文件>]` | 登记一个人的声音：不写 `--wav` 时从麦克风录 10 秒；只保存声纹的数值，不保存录音 |
| `miyu talk status` | 现在的状态：开关、花名册里有谁、会话编号、最近几条记录 |

**配置**（都可以不设）：`names`（AI 的名字，一组，默认是空的）、`persona`、`preset`、`microphone`。
AI 的名字不许写死：只用配置里的；配置是空的就没有「叫名字」这个信号。

### 乙、会话

- 平台 `talk`，场所 `talk:local`，种类是群，沙盒关掉，不显示图片。清单 `[connection]` 写 `owner = "talk:owner"`。
- 花名册里登记的名字和 `talk:owner` 的对应：配置 `owner_voice` 写的那个名字的人是主人，他的话的身份是 `talk:owner`；
  别的人是 `talk:<花名册里的写法>`。`owner_voice` 没设时，头一个登记的人是主人。
- 听到的每一句都记成旁听（`session.send` 带 `as`、`venue.msg`、`ambient: true`），记下核心交回的序号。
- 场控说开始一轮时调 `session.respond`：`to` 是这一轮回的那几行的序号；没有行可回时用 `facts`；`tail` 是下面「当前情况」那一句。
  有一轮在跑时再调它，核心会把这几行并进去。
- 调核心的事都放在同一个线程上按先后做，这样开始一轮时它回的那几行一定已经记好、序号已经拿到。引擎的「头脑」接口要求马上交回行号：
  行号自己发，和核心的序号对应起来。
- 订阅会话的事件，变成引擎要的消息：这一轮开始了、出了一段字（只要正文的块，思考和工具的块不要）、开始用工具、工具回来了、这一轮结束了。
- 打断：`session.interrupt`（排着的留着），再用 `session.note` 记下听到了哪里。
- 会话被删了（`session_not_found`）：重开一个，照语音助手的做法。

群场所、关沙盒、旁听、`session.respond` 这一套，只有接入平台的桥能用。先在独立的数据根里用假的模型服务试通这几个调用，再写别的。
**试不通就停下来告诉我**，把核心回的错误码原样带上，不要改用别的会话种类绕过去。

### 丙、给模型看的字

给模型看的字只有下面这些，都是英文短句。每一处都记进 `docs/prompt-ledger.md`（照现有的格式）。不许自己另加、改写；
你认为哪一句不合适，写进说明里由我决定。

**建会话时记一次**（`session.note`）：

> Replies in this session are spoken aloud through text-to-speech; listeners hear them and do not see text. Several people may speak. Each line carries the speaker's name; a name ending in ? is uncertain, and # followed by a number is a voice that has not been named. Speech is transcribed by a recognizer and may contain wrong words.

**每一轮的当前情况**（`tail`）：

| 情况 | 字 |
|---|---|
| 有人对它说话 | `<name> just spoke to you.` |
| 文字参与者的消息（这一步用不到，先写上） | `Text messages arrived.` |
| 不确定是对谁说的 | `It is unclear whether the last speech was meant for you. Calling stay_silent keeps you silent this turn.` |
| 安静了很久 | `Nobody has spoken for <n> seconds. Calling stay_silent keeps you silent this turn.` |
| 补上名字 | `Your last reply did not say: <words>.` |

**打断以后记一次**（`session.note`）：照语音助手现有的那一句（`crates/miyu-voice-assistant/src/conversation.rs` 里记「听到哪里」的那一句），
在后面接上被停的那一句大约播到的地方。先读它现在的原文，新的一句和它保持同样的写法。

**没说出来的句子**（`session.note`）：`These sentences were prepared but not spoken: <sentences>`

**工具** `stay_silent`，说明：`Stay silent this turn.` 没有参数。它被调用时，这一轮算「它选择不说」。登记的办法照语音助手的 `end_conversation`。

### 丁、把五样东西换成真的

| 引擎要的 | 真的实现 |
|---|---|
| 认字 | 声音写成 16 kHz 单声道 wav，存成 blob，调总线 `stt.transcribe` |
| 合成 | 调总线 `tts.synthesize`（要 wav，带上会话的人格），取回 blob |
| 念得出来的转换 | `voice_common::speakable` |
| 嘴 | `voice_common::speaker`，用 LV-4 加的两个方法 |
| 头脑 | 上面「会话」一节 |
| 记录 | 一行一条 JSON，写进这个包的状态目录；文件有大小上限，到了就换一个，只留最近的两个 |

收音：`voice_common::mic`，重采样到 16 kHz。整机的麦克风锁要拿，拿法照听写的那一种（语音助手会让出来）。
另有一个测试用的环境变量 `MIYU_TALK_TEST_MIC=<wav>`：设了就不开真的麦克风、不碰麦克风锁，按真实的速度喂这个文件，放完以后一直喂静音。
文件必须是 16 kHz 单声道，不是的话报错退出，不要悄悄地喂。再有一个 `MIYU_TALK_TEST_MIC_AFTER=<wav>`：收到信号 `SIGUSR1` 时把这一段接着喂进去，
用来测打断（Windows 上没有这个信号，这一条只在 Unix 上编）。

模型：人声检测和声纹模型，头一次启动时下载到这个包的缓存目录，照钉死的 SHA-256 校验（仓库规矩第 5 条，用 `voice_common::download`）。
声纹模型用 `wespeaker_zh_cnceleb_resnet34.onnx`；校验和先从实验目录里已经下好的那一份算出来，再到发布页核对文件大小一致。

`voice-hear` 的 `sherpa` 特性在这个包里打开。

### 戊、端到端的脚本

`tools/e2e/run-talk.sh`，照 `tools/e2e/run-turn.sh` 的搭法：独立的数据根、假的模型服务（`fake_chat.py`）、假的合成服务（`fake_tts.py`）、
把 `voice-input`、`say`、`voice-trial` 三个包从目录装进去。播出来的声音照 `gap.sh` 的办法经 ALSA 的 file 插件录下来。
假的合成服务现在回的是静音；这一步要量音量有没有被压低，所以让它（或者它的一个副本）回一段固定频率的正弦波，时长和字数成正比。

## 三、不做什么

- 不改 `miyu-voice-assistant`、`miyu-voice-input`、`miyu-say` 的代码和清单。
- 不做声音上的名字检测（用 LV-4 里按文字找名字的兜底）。
- 不接文字参与者（没有弹幕）。
- 不用真的模型，不用真的合成，不打开真的麦克风和音箱。

## 四、验收

1. 单元测试：会话那一层（行号和序号的对应、调用的先后、会话被删了重开、事件到引擎消息的转换）用假的核心测，照语音助手测试里假核心的写法。
   每个测试证明会红。
2. `run-talk.sh` 跑通下面的场景，每一条都要从记录、假服务的日志、录下来的声音里拿出证据：
   - 登记：用录音里主播的一段登记，`miyu talk status` 里看得到这个人。
   - 一句来回：开着「对它说」，喂主播的一句话。会话里多了一条旁听的记录，身份是 `talk:owner`；开始了一轮，`to` 是这一条的序号，
     `tail` 是对的；假的合成服务收到了回答的每一句；录下来的声音里，第一句开始的时刻离喂进去的那句话结束在 200 毫秒以上。
   - 句和句之间：录下来的声音里量出每一句的起止，同一轮里句和句之间的空隙各是多少（这个数只报告，不设及格线）。
   - 压低和打断：它在说的时候用 `SIGUSR1` 喂进一段 3 秒的人声。录下来的声音里先看到音量降到约四分之一，约 0.4 秒以后停下；
     会话里有打断的记录和「听到了哪里」。
   - 短促的一声不打断：喂一段 0.4 秒的人声。音量降下去又回来，没有停。
   - 让它停：它在说的时候 `miyu talk stop`，声音停下。
   - 没开「对它说」、配置里没有名字：喂一句话，记了旁听，按「不确定」处理；假的模型服务这一轮什么都不回时，没有声音出来。
   - 全程没有系统通知，没有提示音（说明你是怎么确认的）。
3. 检查项：`miyu-voice-trial` 和改到的库各自通过 fmt、clippy（`--all-targets -D warnings`）、test、doc。每个 `.rs` 不超过 500 行。
   Windows 目标上的 clippy 这一步能查就查，查不了（要链 sherpa 的库）就写明没查。

## 五、结果

2026-12-15 填。实验的脚本、日志、录下来的声音都在实验目录 `lv5/`（过程见 `lv5/notes.md`），没有进仓库。

### 没做成的（要你定）

1. **`MIYU_TALK_TEST_MIC_AFTER` 和 `SIGUSR1` 没有做。** 收信号要么用 `unsafe`（仓库禁用），要么加依赖：`nix`（`SigSet::thread_block` 加 `SigSet::wait`，都是安全的接口；`nix 0.31.3` 已经在 `Cargo.lock` 里，是别的包间接带进来的）或者 `signal-hook`。施工单只许用仓库已经在用的依赖，所以停在这里。推荐加 `nix`（只开 `signal` 特性，只在 Unix 上编）。
   因此「压低和打断」「短促的一声」两个场景是把人声**事先拼进麦克风文件**（主播那句话结束以后 9 秒，AI 正在说第二句）跑的，不是收到信号才喂。
2. **短促的一声会打断**（场景没通过，见下表）。原因：Silero 静了 0.6 秒才报「不说了」（`min_silence_duration`，试用包里我取的 0.6，同 LV-1 回放工具的默认），引擎照「到达心脏的时刻」把人声开口、结束交给场控（LV-4 先定的第 13 条），场控看到的人声长 0.4 秒加上这 0.6 秒的滞后，超过 700 毫秒（`cut_after`）就停下、打断。日志里是 `Duck(Onset)` 以后 700 毫秒 `LetFinish`、`Interrupt`，887 毫秒才 `Unduck(VoiceEnded)`。我没有改引擎、场控的默认值，也没有为了这个场景去改 0.6。可以选的改法：人声结束用听那一头算出来的时刻（`Event::Quiet { at }` 已经扣掉了滞后）而不是到达的时刻；或者场控的 700 毫秒从「人声开始」算、减去检测器的滞后；或者把 `min_silence_duration` 调小（会多切句）。推荐第一种。

### 改了哪些文件

- 新的 crate `crates/miyu-voice-trial`（11 个模块、8 个测试文件，最长的 `desk.rs` 415 行）：`main.rs`（命令行和 `serve`）、`service.rs`（起引擎、方法、`stay_silent`、事件）、`desk.rs`（头脑的真实现：调核心的事排在一个线程上）、`turns.rs`（会话事件到引擎消息）、`words.rs`（给模型看的字）、`parts.rs`（认字、合成、嘴）、`capture.rs`（收音、测试的麦克风）、`journal.rs`（记录）、`people.rs`（花名册）、`models.rs`、`settings.rs`。
- 清单 `package/voice-trial/package.toml`（包编号 `voice-trial`，命令 `talk`，平台 `talk`，`owner = "talk:owner"`，依赖 `voice-input`、`say`，没有 `notify` 能力）。
- `voice-engine`：只加不改，见下面「对前几步的库加了什么」。
- `tools/e2e/`：新加 `run-talk.sh`、`fake_chat_talk.py`、`fake_tts_sine.py`、`record_paced.py`、`talk_measure.py`、`talk_mic.py`，现有的没改。
- `docs/prompt-ledger.md` 加了 5 行；`Cargo.lock` 只多了 `miyu-voice-trial` 这一个工作区成员，没有新的第三方包。

**不发布**：查了 `xtask/`、`tools/`、`.github/workflows/`，没有遍历 `package/` 的地方。`release.yml` 一个个点名打包（`voice-input`、`say`、`voice-assistant`），这个包不在里面；`cargo xtask licenses` 取整个工作区的依赖图，试用包没有带进新的第三方包，`THIRD-PARTY-LICENSES.txt` 不变（没有跑 xtask，是照 `Cargo.lock` 的差异判断的）。CI 的 `cargo clippy`、`cargo test` 是整个工作区，会带上它（只是检查，不打包）。

### 对前几步的库加了什么

`voice-engine` 的 `Handle::enroll(name, voice)`：往耳朵的花名册里登记一个人（`miyu talk enroll` 要在引擎跑着的时候登记，原来没有入口）。运行时的共用结构加了一格「要登记的人」，耳朵每收一块声音以前先登记；`Handle::enroll` 交一块空的声音叫醒它。`runtime.rs` 400 → 423 行，`git diff` 没有删除的行；测试 `runtime/tests/enroll.rs`（登记了的人下一段话就认得出，没登记的是 `?`）。`voice-floor`、`voice-hear` 没有动。

### 核心那几个调用（装好的 2026.12.1，独立的数据根，假的模型服务）

| 调用 | 发的参数 | 核心的回应 |
|---|---|---|
| `venue.plugins` | `{"venue":"talk:local","on":["voice-trial"]}` | `{}` |
| `venue.session` | `{"venue":"talk:local","kind":"group","images":false,"sandbox":false}` | `{"created":true,"session":"01a2797d-…"}` |
| `session.note` | `{"session","facts":[{"kind":"voice","text":<建会话时那一句>}]}` | `{"events":[2]}` |
| `subscribe` | `{"stream":"events","session"}` | 订阅的状态（默认人格时没有 `persona`） |
| `session.send` | `{"session","text","as":{"external":"talk:owner"},"venue":{"msg","ambient":true,"name":"阿明"}}` | `{"cwd","events":[3]}`；`message.user` 的 `by` 是 `{"kind":"external","venue":"talk:local","id":"talk:owner","owner":true,"role":"member"}`，模型看到 `[21:05] 阿明 (owner) [msg=…]: …` |
| `session.respond`（空闲时） | `{"session","to":[3],"tail":"阿明 just spoke to you."}` | `{"events":[4,…,14]}`；`turn.started` 的 `body` 有 `trigger`、`triggers:[3]`、`tail`，它的推送**比回应先到**；`tail` 接在请求最末尾 |
| `session.respond`（有一轮在跑时） | `{"session","to":[22]}` | `{"events":[23]}`，23 是 `turn.joined`（`triggers:[22]`） |
| `session.respond`（只有事实） | `{"session","facts":[{"kind":"voice","text":…}]}` | `{"events":[37,38]}`：事实一条、`turn.started`（只有 `trigger:37`） |
| `session.interrupt` | `{"session","queued":"keep"}` | 在跑时 `{"events":[33,34,35]}`（打断的 `message.assistant`、`model.called`、`turn.ended` interrupted），同步；已经结束的 `not_running`（-32010） |
| `stay_silent` 的结果 | `{"blocks":[],"end_turn":true}` | 收了，`tool.result` 带 `end_turn:true`，不再请求模型，这一轮 `completed` |
| 出错 | 回过的再 `to`、不是旁听的序号、没有的会话 | `already_answered`（带 `data.messages`）、`not_ambient`（带 `data.messages`）、`session_not_found` |

文档里没写、试出来的（文档和实际不一样的地方）：

1. 并进来得晚（模型这一步已经在出字，`message.assistant` 的 `seen` 比 `turn.joined` 的序号小）时，核心先把这一轮 `completed` 结束，再另开一轮（`turn.started` 的 `trigger` 是 `turn.joined` 的序号，带着原来那一轮的 `tail`）回它们。`venues.md` 写的是「并进这一轮，AI 在下一步就能听到」。`turns.rs` 照试出来的做：这时不把前一轮的结束交给引擎，接着的那一轮算同一轮。
2. `turn.started` 的推送比 `session.respond` 的回应先到（文档没写先后）：所以开始一轮以前先登记「等哪几行开的轮」。
3. 模型这一轮什么字都没回（空的回答）时，核心隔 1、2、4、8 秒重试，一共请求了 5 次（「不确定」场景的假模型日志）。文档里没找到这一条。
4. 只有事实又带 `tail` 时，同一句在请求里出现两次（事实一次、末尾一次）。所以没有行可回时只把那一句作为事实，不另带 `tail`（见「我先定了的」第 3 条）。

### 验收第 1 条：单元测试

`miyu-voice-trial` 23 个测试，`voice-engine` 42 个（LV-4 的 41 个加登记的 1 个），全部通过。会话那一层用开发包的 `FakeCore`（照语音助手的写法）：头脑马上交回行号、做的那一头先记旁听拿到序号再开始一轮（调用的先后和参数逐个核对）；没有行可回时只带事实、并进不带 `tail`；记旁听时会话没了，重开（再记一次说明、再订阅）、这一句发进新会话、之后的轮用新会话的序号；打断（`queued: keep`，`not_running` 照样记听到了哪里）、没说出来的、被拒的告诉引擎结束；队列满了丢新来的、记一笔、不卡住。事件转换用试出来的那几串事件：一整轮（思考块的字不交、工具开始和回来、下一次响应的块编号从头数）、并进得晚接着同一轮、模型看到了的或者被打断的照常结束、只有事实的轮、没登记的轮和别的会话不交、留着的有上限。另有给模型看的字、记录（换文件只留两个、最近几条有上限）、花名册、配置、测试麦克风的格式检查、工具和方法的登记。

### 验收第 2 条：端到端（`tools/e2e/run-talk.sh <场景>`，每个场景一个独立的数据根）

证据来源：「会话」是数据根里的会话日志（`root/sessions/*/0*.jsonl`），「假模型」「假合成」是两个假服务的日志，「录音」是 `record_paced.py` 量的每 10 毫秒（时刻是 Unix 秒，同一个钟）。喂的起点：脚本看到 `miyu talk status` 说 `running: true` 的那一刻 T0，收音的线程不晚于这一刻开始按真实的速度喂，所以喂进去的那句话结束得不晚于 T0 加它在文件里的位置；「第一句离那句话结束」是照这个算的下限。

| 场景 | 结果 | 证据 |
|---|---|---|
| 登记 | 通过 | `miyu talk enroll 阿明 --wav`（主播的三段，9.5 秒）回 `enrolled 阿明 (owner) (9481 ms of voice)`；`miyu talk status` 印 `people: 阿明 (owner)`、会话编号 |
| 一句来回 | 通过 | 会话：`message.user` 序号 3，`by.id` 是 `talk:owner`、`owner:true`，`venue.ambient:true`；`turn.started` 的 `triggers:[3]`、`tail` 是 `阿明 just spoke to you.`；假模型收到的最后一条消息末尾是这一句；假合成收到回答的 3 句（每句一个请求，`voice alloy`）；录音里第一句开始在那句话结束以后**至少 2187 毫秒**（另外三个场景 2034～2938 毫秒，包括识别冷启动） |
| 句和句之间 | 只报告 | 录音：一轮 3 句之间 **41、70 毫秒**（同一个场景早先一遍是 404、71 毫秒）；长回答的场景 40～76 毫秒 |
| 压低和打断 | 通过（人声是拼进麦克风文件的，不是 `SIGUSR1`） | 录音：第二句里音量降到 **0.25 倍**（均方根 0.352 → 0.088），**685 毫秒**以后声音停了（这一句 3.9 秒只放了 2.6 秒）；会话：`The person cut in while you were speaking. They heard your reply up to: “今天我们来完整地体验一下这个系统，从安装开始一步一步地做。先把安装盘准备好，然后在电脑的启动” The rest was not read aloud.`（播完的第一句接上第二句播到的地方）和没说出来的 4 句。另一遍插话落在一句的末尾：降到 0.25 倍，这一句放完以后不再放（场控让它说完，`LetFinish`）。停下比施工单说的约 0.4 秒晚：场控从开口（检测到人声以后）算 700 毫秒才停，压低也是在开口那一刻，所以录音里压低到停下大约 0.7 秒 |
| 短促的一声不打断 | **没通过**（人声是拼进去的） | 录音：音量降到 0.25 倍，**904 毫秒**以后回到原来的音量，这一句放完；可是后面 4 句没有再放：会话里有打断的记录和没说出来的 4 句，这一声还被认成字（`机还是。`，说话人 `?`）记成一行、开始了新的一轮。原因见上面「没做成的」第 2 条 |
| 让它停 | 通过 | 脚本在第一句放着时敲 `miyu talk stop`（敲的时刻 1797336249.934）；录音里声音在 **164 毫秒**以后停了，之后没有声音；会话：打断的记录（听到第一句的前半截）和没说出来的 5 句 |
| 没开、没有名字 | 通过 | 会话：旁听记成 `talk:owner`；`turn.started` 的 `tail` 是 `It is unclear whether the last speech was meant for you. Calling stay_silent keeps you silent this turn.`；假模型这一轮什么都不回（核心重试了 4 次，见上）；假合成**没有收到请求**，录音里音箱**一次都没有打开** |
| 没有通知、没有提示音 | 通过 | 代码里没有 `notice.post`、`chime`；清单没有 `notify` 能力；核心日志里没有 `notice`；会话总线、真的运行时目录在命名空间里都看不到；录音里音箱只在第一句要放时打开（比第一句早约 30 毫秒），每一段声音都是假合成的那五个频率之一，「不确定」场景里音箱一次都没开（登记、开开关都不响） |

另外量到的：场控说「播」到录音里出声约 180 毫秒（嘴的线程、rodio、ALSA 的缓冲；场控那一头的时刻来自试用包自己的记录，只作参考）。

### 验收第 3 条：检查项

`miyu-voice-trial`、`voice-engine`：`cargo fmt --check`、`clippy --all-targets -D warnings`、`test`、`doc`（`-D warnings`，加和不加 `--document-private-items`）都通过；Windows 目标（`x86_64-pc-windows-gnu`）上 `voice-engine`、`miyu-voice-trial` 的 `clippy --all-targets -D warnings` 都通过（只是检查，不链接 sherpa 的库；Windows 上真的编、跑没有试）。三台 CI 没有跑。每个 `.rs` 不超过 500 行。代码、测试、脚本里 AI 没有名字（配置 `names` 默认是空的；测试里的人叫阿青、阿明、小林）。

### 改坏会红

30 处，写成「环境变量 `LV5_MUT` 等于编号才生效」（`lv5/mutate.py`），编一次、马上从备份恢复并核对一致、源码里没有 `LV5_MUT`，再对每个编号跑编好的测试程序（`lv5/mutrun.log`）。不设编号时全过；30 处每处都有测试变红；新加的 24 个测试（试用包 23、引擎 1）每个至少被弄红过一次。恢复时用的复制保留了旧的修改时间，cargo 没有重编，测试程序里还留着改坏的代码（不设变量时不生效）：发现以后改了文件时间、重编、重跑门禁，确认测试程序里没有 `LV5_MUT`。

| 范围 | 处数 | 举例 |
|---|---|---|
| 会话那一层 | 11 | 主人不认成 `talk:owner`、行号对错序号、不带 `tail`、只有事实也带 `tail`、并进带 `tail`、会话没了不重开、打断时排着的发出去、被拒了不告诉引擎、队列满了不记、新会话不记说明 |
| 事件转换 | 7 | 思考块的字也交、并进晚了也结束、接着的一轮又交开始、打断的也等接着的一轮、登记的不设上限、被拒的还等着、只有事实的轮认不上 |
| 给模型看的字 | 4 | 听到的不算播完的那句、秒数写成毫秒、没说出来的不加引号、没有词也写补上名字 |
| 记录、花名册、配置、收音、工具、方法 | 7 | 不换文件、最近几条不设上限、主人是最后登记的、花名册不设上限、空名字也收、双声道也喂、`stay_silent` 不结束这一轮、`#编号` 也能登记 |
| 引擎 | 1 | 登记了不进花名册 |

### 我先定了的（请你看）

1. **头脑的事件怎么对上轮**：开始一轮、并进以前先登记「等哪几行开的轮」，照 `turn.started` 的 `triggers` 认；只有事实的轮认最早登记的那一个；并进得晚的接着同一轮（见上面文档和实际的第 1 条）。没登记的轮（别人开的）不交给引擎。
2. **轮的事件**：开始了 = `turn.started`；出了一段字 = `model.delta` 里正文块的 `text`（照 `start` 记块的种类，`message.assistant` 以后块编号从头数）；开始用工具 = 块种类是 `tool_call` 的 `start`（供应商侧工具 `hosted_tool` 不算，它没有 `tool.result`）；工具回来了 = `tool.result`；结束了 = `turn.ended`。
3. **没有行可回**（安静了很久）：当前情况那一句作为事实（kind `voice`）开始这一轮，**不另带 `tail`**（带了同一句会出现两次）。补上名字（第 7 种）这一步没有词可写，不写半句。安静了很久的秒数用离人声上次结束多久，没有过人声的用离 AI 上次说完多久。
4. **打断以后那一句**：照语音助手原文，`{heard}` 换成「完整播完的最后一句」接上「被停的那一句播到的地方」，合起来加一对引号；什么都没听到的写 `nothing.`。**没说出来的句子**：每句加引号，空格隔开。
5. **说话人的写法**：引擎交来的行里没有把握程度，所以「名字后面带 ?」这种写法现在出不来，只有认不出的人是 `?`（说明那一句里写了 `?` 结尾表示不确定）。要按把握程度加 `?`，引擎的 `Line` 得加一个字段，这一步没加。身份：主人 `talk:owner`，别人 `talk:<写法>`（`talk:#1`、`talk:?`）；`venue.name` 是写法本身。
6. **登记**：方法 `enroll` 在跑着的进程里做（要声纹模型）；`--wav` 的文件必须是 16 kHz 单声道；超过 10 秒的取中间 10 秒；名字最多 64 个字，不能以 `#` 开头、不能以 `?` 结尾（和引擎给没登记的人的写法分开）；花名册最多 32 个人，存在状态目录的 `people.json`（只有数值）。
7. **人声检测静多久算说完**：0.6 秒（同 LV-1 回放工具的默认）。短促的一声没通过和它有关，见上面。
8. **配置改了**：都是程序下次启动时生效（清单不写 `applies`，默认 `program_start`），试用包不做当场生效。
9. **记录**：`talk.log`，一个文件 1 MiB，到了改名成 `talk.log.1`；引擎的记录照调试写法记成一个字段；内存里留最近 8 条给 `status`。
10. **会话开不成**（起来时核心拒了）：下一件要调核心的事来时再开一次。
11. **端到端的录音**先经 ALSA 的 `plug` 转成 16 位整数再给 `file` 插件：`file` 插件写 32 位浮点时 wav 头也写成整数 PCM，量出来的音量不对（第一遍就是这样，看不出压低）。

### 收尾

每个场景结束时先 `miyu core stop`（核心停掉扩展），再按进程号停掉自己起的假服务、录音的，最后列出 `run.sh` 起的那个 scope 的 `cgroup.procs`，除了脚本自己和祖先没有别的进程（每次都印 `no leftover processes in this scope`）。没有用按名字匹配的写法。
