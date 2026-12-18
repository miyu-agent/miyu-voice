# LV-9 场景和文字参与者：别的包把一个会话交给对话引擎，把文字消息交进来

分支：`step/LV-1-切句认人`（接着 LV-6 的提交 `a497b0c` 做）。

## 一、为什么

直播时，弹幕和礼物由直播包读（另一个仓库），麦克风和「什么时候说话」由对话引擎管（这个仓库）。两边要在同一个会话里：观众的弹幕、主播说的话、AI 的回答都记在一起，模型才看得到完整的现场。

核心的规则（12-15 查核心的代码和文档确认的）决定了这件事的做法：

1. 接平台的包只碰得到**自己平台**的场所的会话。平台不同的两个包碰不到对方的会话，核心一律回 `session_not_found`。
2. 两个包可以声明同一个平台，这时两边都碰得到这个平台的场所会话。
3. 总线只有一问一答，没有订阅。要推事件给对方，只能反过来再调对方提供的方法。
4. `venue.plugins` 每次整份替换，只有这个场所的平台的包能写。

所以做法是：约定一个共用的平台名 `live`，直播包和引擎的宿主都声明它。直播包造会话、往里记弹幕；引擎的宿主往同一个会话里记听到的话、开始和打断每一轮。两边经总线说两件事：「现在用这个会话」和「来了一条文字」。

引擎现在的宿主是试用包 `voice-trial`，以后换成语音助手。这一步定下来的总线约定，换宿主以后不变。（施工 LV-55 起宿主是语音助手
`voice-assistant`，试用包删了。）

## 二、总线约定（这一节是两个仓库共同遵守的，改它要两边一起改）

### 引擎的宿主提供名字 `conversation`

**`conversation.scene`**：把引擎切到别的包给的会话上，或者切回去。

参数：

| 字段 | 含义 |
|---|---|
| `on` | 真：切过去。假：切回宿主自己的会话 |
| `venue` | 场所编号，例如 `live:12345`。平台必须是 `live` |
| `session` | 会话编号。调用的一方已经用 `venue.session` 造好 |
| `owner` | 主人在这个场所里的身份，例如 `live:owner`。宿主把登记为主人的那个声音说的话记成这个身份 |
| `notify` | 可选。调用的一方在总线上提供的名字；给了的话，宿主把字幕用的事件推给它的 `event` 方法（见下） |
| `banned` | 可选（LV-14 加的）。字符串数组：念之前的禁词，AI 的回答里带了其中一个（去掉两头空白、不分大小写、包含就算，同直播包筛子）的句子不念、不上字幕。最多 2000 个词，每个最多 64 个字，超了回 `bad_params`；空的、只有空白的不算。不给或者空数组就是不过滤；同一个包再发 `on` 时换成新的一份；场景关掉（或者场景里的会话没了）以后作废 |
| `plain_after_ms` | 可选（LV-17 加的）。整数，0 到 600000：这个场景开着的时候，普通的文字（`kind` 是 `plain`）要离 AI 上次说完多少毫秒才开一轮。和切换同一时刻交给场控，只管普通的文字，点名的、付费的、人对 AI 说话、不确定的语音、安静了很久的规则都不变。不给用宿主自己的默认值（LV-43 起是 0，原来 4000）。不是整数、超出范围回 `bad_params`，场景不开，原来的场景不动。`on` 为假时不看它；场景关掉、同一个包换成没给这个数的会话，回到宿主的默认值 |
| `speak_max_ms` | 可选（LV-23 加的）。整数，0 到 600000：这个场景开着的时候，一轮最多说多久。一轮里说的不超过这个数，除非头一句本身就比它长（LV-25 改的）：一轮里一句话播完时，这一轮已经播出去的声音加起来不短于这个数，或者已经完整播过至少一句、排在下一句的那一句播了会超过这个数（下一句的时长加上已经播出去的严格大于它），这一轮到此为止，会说超的那一句不开始：后面排着的、还在合成的、模型还没写完的都不念，宿主收住这一轮（`session.interrupt`，不往会话里记新的话），没念的句子照「没说出来」那一条告诉模型。正在播的那一句一定播完，不在句子中间切；只有一句、这一句本身就超过这个数的，播完这一句为止。只管不是主人直接说的轮（`session.respond` 没带 `direct: true` 的，含并进的）；被闸住的轮算说了话，不算「它选择不说」，欠的致谢照已经播完的句子判断。给了并且大于 0 才有这道闸；不给或者 0 没有。不是整数、超出范围回 `bad_params`，场景不开，原来的场景不动。`on` 为假时不看它；场景关掉、同一个包换成没给这个数的会话，没有闸 |

回应（`on` 为真时）：`{"plugins": [...], "names": [...]}`。`plugins` 是宿主的场所插件名（试用包时是 `["voice-trial"]`，施工 LV-55 起是语音助手的 `["voice-assistant-silent"]`），调用的一方要把它们并进自己对这个场所的 `venue.plugins` 的 `on` 里，AI 才有「这一轮不说」的工具。`names` 是宿主配置里 AI 的那几个叫法（字符串数组，可以是空的），调用的一方用它判断哪条文字叫了 AI（`kind` 填 `named`），这样叫法只在一处配置。`on` 为假时回应是 `{}`。

规则：

- `on` 为真时，宿主先订阅这个会话的事件；订阅不上（碰不到、没有这个会话）就回错误，不切。
- 同一时刻只有一个场景。已经有场景时再来 `on`：同一个包发来的算换会话，别的包发来的回错误 `busy`。
- 只有打开场景的那个包能关。宿主重启以后场景没有了，回到自己的会话。
- 切换的那一刻：正在跑的一轮打断，排着的句子丢掉，「对它说」的开关关掉。花名册、认人不变。`plain_after_ms` 在同一刻换上（LV-17），`speak_max_ms` 也是（LV-23）。
- 在场景里，别人的话记成 `live:<花名册里的写法>`，主人的话记成参数里的 `owner`。
- 建会话时的那一句说明（「回答会被念出来……」）在场景里由宿主照旧记一次：切过去以后，这个会话里还没有记过就记。直播间自己的说明由直播包记，宿主不管。

**`conversation.write`**：来了一条文字。调用的一方已经把它记进了会话（旁听），这里告诉引擎。

参数：

| 字段 | 含义 |
|---|---|
| `seq` | 这一条在会话里的序号（`session.send` 交回的 `events[0]`） |
| `from` | 发的人的名字（给场控和日志看的） |
| `text` | 文字 |
| `kind` | `plain`、`named`（叫了 AI）、`paid`（付费） |
| `words` | 只有 `paid` 用：致谢里必须说到的词（通常是发的人的名字；名字不完整时是空的） |
| `msg` | 可选（LV-43 加的）。这一条记进会话时的 `venue.msg`：宿主开轮时写进「只回这几条」那块事实（`msg=<它>`）。写了必须是非空、不超过 128 字节、不带控制字符的字符串，不然 `bad_params` |
| `external` | 可选（LV-43 加的）。这一条记进会话时的 `as.external`（例如 `live:u1001`）。**现在不用**（LV-60 拿掉支线以后没有用处了）：照旧检查写法（同 `msg`，写错的 `bad_params`）、收下，不拿来做什么；已经发出去的直播包还在交，所以不拒 |

回应：`{}`。没有场景、或者不是打开场景的那个包调的：回错误 `no_scene`。不是付费的文字、而宿主里还没播完的回答已经有 3 条（LV-47 从 8 改的；被人声打断、留着等接着说的也算），或者在「让它停」以后 30 秒里：回错误 `busy`（LV-43 加的），这一条宿主没收下（调用的一方当成被限流丢掉）；付费的不回 `busy`。经核心的 `bus.call` 到调用方时，错误的 `reason` 是核心的 `method_failed`，宿主的错误码在 `data.code`（LV-43 端到端实测：`{"reason": "method_failed", "code": "busy", "message": …}`），调用方照 `data.code` 认。

引擎拿到以后：记进行号的本子（之后开始一轮时这个序号可以出现在 `to` 里），交给「对谁说」（判断主播是不是在念这条弹幕），交给场控（`Event::Written`）。LV-43 起宿主同时马上安排模型写（主线空着在主线上开轮；LV-60 起只有主线，忙着就等那一轮结束，不等播完），写出第一句才告诉场控「好了」，场控轮到它才播；写的时候进了工具调用的，手里的播完就让出场，后来写出来的话排在队尾再播。

**`conversation.status`**：`{"scene": 场所编号或者 null, "address": 开关, "people": [...], "names": [...], "banned": 个数}`，给直播包的面板用。`names` 同 `conversation.scene` 的回应。`banned`（LV-14 加的）是现在的禁词有几个（不算空的），不交回词本身；没有场景是 0。`plain_after_ms`（LV-17 加的）是现在生效的数：最近一次开、换、关场景时交给引擎的数，没给的是宿主的默认值（现在是 4000）。场景里的会话没了的时候宿主不切换引擎（同 LV-11），这个数留到调用的一方再开或者关场景为止。开场景的那一方靠这个字段认旧的引擎：旧的引擎没有它，也不认 `conversation.scene` 的 `plain_after_ms`（不报错，照 4000）。`speak_max_ms`（LV-23 加的）同样是现在生效的数，没有闸时是 0；旧的引擎没有这个字段，也不认 `conversation.scene` 的 `speak_max_ms`（不报错，没有闸）。LV-43 起宿主的 `plain_after_ms` 默认值是 0（原来 4000）；另加 `units`（还没播完的文字回答有几条：在写的、写好了排着的、正在播的都算，让出场、手里没有待播句子的不算）、`writing`（正在写的线有几条，主线算一条；LV-60 起只有主线，只会是 0 或者 1，形状不变）。

### 调用的一方（`notify` 给的名字）提供方法 `event`

宿主把这些事推给它，用来做字幕和后台日志。尽力而为：排队、满了丢最旧的、对方出错或者超时不影响引擎。

参数是 `{"events": [...]}`，一次可以带几条，每条：

| `kind` | 带什么 |
|---|---|
| `heard` | `speaker`、`text`、`to`（`ai`、`other`、`unsure`、`post`）：听到并记下的一句话 |
| `saying` | `round`、`id`、`text`、`duration_ms`：AI 的一句开始播了 |
| `said` | `round`、`id`、`outcome`（`finished`、`stopped`、`held`）：这一句播完或者被停了。`held`（LV-47 加的）是被人声打断、停下但留着：人说完以后同一个 `id` 会再来一次 `saying`（从头再播），这一轮不推 `interrupted` |
| `round` | `round`、`state`（`started`、`ended`、`interrupted`、`silent`）：一轮的开始和结束。LV-43 起每个 `state` 都带 `seqs`：这一轮回的是哪几条文字（`conversation.write` 的 `seq` 的数组；文字的回答和它的后续是那一条，补谢是欠谢的那几条，主人说的、不确定、安静太久的轮是空的） |
| `withheld` | `round`、`id`（LV-14 加的）：这一句带了禁词，没有念、没有字幕；不带文字。这一句没有 `saying`、`said` |
| `runaway` | LV-43 起不再推（LV-19 加的「一轮光调工具」的闸拿掉了：写的时候进了工具调用就让出场，不再挡着别人）；让出场以后乱转被收住的，推 `dropped`（`why` 是 `runaway`） |
| `dropped` | `seq`、`why`（LV-43 加的）：这一条文字没回成、不会再回。`why`：`silent`（它选择不说）、`failed`（开不了这一轮）、`runaway`（让出场以后调工具超过 12 批；LV-60 以前是 40 批）、`timeout`（写的时候 60 秒没动静，或者让出场以后跑了 60 秒；LV-60 以前是 180 秒）、`preempted`（LV-60 加的：让出场以后占着主线、手里没有待播的句子，主人说的轮来了，宿主打断了它）、`stopped`（让它停了：还没开过轮的、在后台跑的；LV-51 起也有人从外面打断了它那一轮、它还没开过轮的）、`switched`（换了场景） |
| `cleared` | `session`、`why`（LV-51 加的，`why` 是 LV-53 加的）：这个会话被清空或者压缩了上下文（核心记 `context.compacted`；`why` 是它的 `trigger` 原样：`clear` 人清空，`manual` 人压缩，`auto` 自动压缩）。开会话时记的事实压缩以后只进摘要、清空以后整个不在了（宿主的语音说明、人名说明已经重新记了）；开场景的包要重新记它自己的说明 |
| `capped` | `round`、`spoken_ms`、`dropped`（LV-23 加的）：这一轮说到了场景的 `speak_max_ms`，宿主把它收住了。`spoken_ms` 是落闸时这一轮播出去的声音加起来多少毫秒（因为下一句会说超而落闸的可能小于 `speak_max_ms`，LV-25），`dropped` 是没念的句子有几句（排着的、还在合成的，模型还没写完的不算）。紧接着是这一轮的 `round`（`state` 是 `interrupted`）。这一轮不算「它选择不说」 |

每条都带 `at`（Unix 毫秒）。

## 三、做什么

### 甲、引擎（`crates/voice-engine`）

1. `Handle::write(...)`：文字参与者的入口。心脏收到以后照第二节做三件事。行号的本子里，这一行的说话人是 `from`。
2. 「对谁说」的「念弹幕」规则要用到最近的文字：把这一条交给 `Whom`（它现成的输入）。
3. `Kind::Paid { words }` 原样交给场控，致谢查名字的规则是场控现成的。
4. 头脑的接口不变：`Start.lines` 里会出现文字的行号，试用包的头脑要能把它换成会话里的序号。
5. 给字幕用的事件：引擎的日志（`Log`）里已经有「判断完了」「场控的一笔」。看现有的条目够不够拼出第二节的四种事件；不够的加条目，不另开一条通道。

### 乙、试用包（`crates/miyu-voice-trial`、`package/voice-trial`）

1. 清单：`[connection] platform = ["talk", "live"]`，`owner` 照旧是 `talk:owner`；`[export] provides = ["conversation"]`，方法 `scene`、`write`、`status`。
2. 调核心的那一层（`desk.rs`）改成可以换会话：场所、会话、主人的身份、别人身份的前缀是一组，切场景就是换这一组。切换照第二节的规则。
3. 文字的行：`write` 带来的 `seq` 直接进「行号 → 序号」的表，不再调 `session.send`。
4. 推事件：有 `notify` 时，把日志里的条目转成第二节的四种事件，经一条有上限的队列（256 条）在单独的线程上 `bus.call`；一次最多带 32 条；对方出错只记一笔。
5. `miyu talk status` 多打印一行现在的场景。
6. 给模型看的字不变。`words.rs` 不许改。

### 丙、假的直播包和端到端

1. `tools/e2e/fake-live/`：一个只给测试用的小包（清单加一个小程序，程序可以放在试用包 crate 的 `examples/` 里）。它声明平台 `live`、`owner = "live:owner"`，提供名字 `fake-stage` 的方法 `event`。起来以后照一份脚本文件做事：造群场所 `live:test` 的会话（沙盒关掉），报 `venue.plugins`，调 `conversation.scene`，然后照脚本里的时刻往会话里记几条旁听的文字（身份 `live:u1001` 这样）并调 `conversation.write`。收到的 `event` 原样写进一个文件。
2. `tools/e2e/run-talk.sh` 加场景 `scene`、`paid`、`readout`，见验收。

## 四、不做什么

- 不做直播包本身（另一个仓库的 LV-10）。
- 不动语音助手、`voice-input`、`say`。
- 不做筛选、禁词：交进来的文字已经是筛过的。
- 不改场控的规则和默认值。

## 五、验收

1. 先证明核心这样用是通的（装好的 2026.12.1，独立数据根，假模型），把调用和回应记进结果；有一条不通就停下来报告，不换办法绕：
   - 两个包都声明平台 `live` 能装上。
   - 假的直播包造的 `live:test` 会话，试用包能订阅、能 `session.send` 带 `as`、能 `session.respond`、能 `session.interrupt`、能 `session.note`。
   - 假的直播包在 `venue.plugins` 里带上 `voice-trial`，这个会话里模型的工具面有 `stay_silent`。
   - `as` 是 `live:owner` 的话，`by.owner` 是真。
2. 单元测试全部通过；fmt、clippy、doc 通过；Windows 目标 clippy 通过。
3. 端到端（每个场景一个独立数据根，数据来自会话日志、假模型的请求、录音、假直播包收到的事件）：
   - `scene`：切到 `live:test`；主播说一句话（开关开着），它回答。会话日志里这一句的身份是 `live:owner`、`owner` 是真，在 `live:test` 的会话里；`talk:local` 的会话里没有这一句。假直播包收到了 `heard`、`round`、`saying`、`said`，先后对。然后关掉场景，再说一句，这一句记在 `talk:local`。
   - `paid`：场景里来一条付费的文字（`words` 是 `["样本观众"]`）。它开始一轮，`to` 里有这条的序号，「当前情况」是文字来了的那一句。假模型第一轮的回答故意不说名字，看到场控补一轮、补的那一轮的「当前情况」是没说到名字的那一句。
   - `readout`：场景里来一条普通的文字，6 秒以后主播把这条文字念出来（用合成不了真人声音的话，就从 28 分钟录音里挑一句，把同样的字当文字交进去）。日志里这一句的判断是「对文字参与者说」，不是对 AI。
   - 原来的场景全部重跑，结果不变。
4. 改坏会红：新加和改过的每条规则改坏一次看到测试变红；开关做完以后全部拿掉并重新编。
5. 每个 `.rs` 不超过 500 行。

## 六、结果

2026-12-16 填。脚本、日志、录音、会话日志、假服务和假直播包的记录都在实验目录 `lv9/`（过程见 `lv9/notes.md`），没有进仓库。
下面写明哪些是「实测」（这一次跑出来的），哪些是「读代码或文档判断」。

### 改了哪些文件

- `voice-engine`：`types.rs`（`Msg::Written`）、`runtime.rs`（`Handle::write`）、`heart/listen.rs`（`written`：记进行号的本子、交给「对谁说」的 `Post`、交给场控的 `Event::Written`；`Entry::Judged` 带字）、`entry.rs`（`Judged` 加 `text`；新加 `Round`、`Saying`、`Said` 三种记录和 `RoundState`）、`heart.rs`（场控的开始、打断、结束三笔另记成 `Entry::Round`）、`heart/speak.rs`（数这一轮交给场控了几句，一句没交的结束记成 `silent`）、`heart/play.rs`（嘴报开始播记 `Saying`，播完、停了记 `Said`）、`lib.rs`。新测试 `heart/tests/written.rs`（6 个）。
- `miyu-voice-trial`：`desk.rs`（场所、主人的身份、别人身份的前缀合成一组 `Place`；行号的表带付费的词；每一轮记着在哪个会话里开始；`Work::Scene`、`Work::Text`，`Work::Unsaid` 带轮）、新的 `desk/scene.rs`（打开、换、关掉场景）、`desk/rounds.rs`（开始、并进、打断、记事实，从 `desk.rs` 拆出来，`desk.rs` 不然 579 行）、新的 `notify.rs`（推字幕用的事件）、新的 `service/conversation.rs`（总线上的三个方法）、`service.rs`（登记、起推事件的线程、`status` 多 `scene`）、`journal.rs`（`EngineLog` 也交给推事件的队列）、`main.rs`（`miyu talk status` 多印 `scene:` 一行）。新测试 `desk/tests/scene.rs`（5 个）、`notify/tests.rs`（4 个）、`service/tests/conversation.rs`（3 个）。假直播包的程序 `examples/fake_live.rs`。
- 清单 `package/voice-trial/package.toml`（`platform = ["talk", "live"]`，`[export] provides = ["conversation"]`、三个方法）；新的 `tools/e2e/fake-live/package.toml`；`tools/e2e/run-talk.sh`（场景 `scene`、`paid`、`readout`，会话日志按会话分开印）；`docs/prompt-ledger.md`（三行的「用在哪里」补了场景里的用法，原文一个字没改）；第二节加了 `names`（协调方 12-16 的补充）。
- `words.rs` 没有改；没有新的给模型看的字；没有新的依赖（`Cargo.lock` 不变）。最长的 `.rs` 是 `desk.rs` 480 行、`voice-engine/src/runtime.rs` 438 行。

### 验收第 1 条：核心这样用通不通（实测，先做的）

装好的 2026.12.1，独立数据根 `lv9/sbx-probe`，假模型。假直播包是 `fake_live`（平台 `live`、`owner = "live:owner"`）；另一边是同一个程序装成 `voice-trial`，清单就是试用包的新清单，只把 `[process] args` 改成带探针的脚本（`diff` 只有这一行），`voice-input`、`say` 照依赖一起装。调用和回应原样在 `lv9/probe/out-live/calls.jsonl`、`lv9/probe/out-host/calls.jsonl`。五条都通，没有一条要绕。

| 谁调 | 调用 | 回应 |
|---|---|---|
| 安装 | 两个包都声明 `live` | 都装上；`bus list`：`conversation` 由 `voice-trial` 提供、可用；`fake-stage` 由 `fake-live` 提供、可用 |
| 假直播包 | `venue.session {venue live:test, kind group, images false, sandbox false}` | `{created true, session …}` |
| 假直播包 | `session.tools`（插件没开） | 没有 `stay_silent` |
| 假直播包 | `bus.call conversation.scene {on, venue, session, owner live:owner, notify fake-stage}` | `{plugins ["voice-trial"], names []}`；探针收到的 `method.call` 带 `from: "fake-live"` |
| 假直播包 | `venue.plugins {venue live:test, on ["voice-trial"]}`，再 `session.tools` | `{}`；有 `stay_silent`（source 是 `voice-trial` 包） |
| 假直播包 | `session.send` as `live:u1001`、`ambient`，再 `bus.call conversation.write` | `events [4]`；`{}` |
| 试用包一边 | `subscribe {stream events, session}` | 订阅的状态，之后推来事件 |
| 试用包一边 | `session.send` as `live:owner`、`ambient` | `events [2]`，`by` 是 `{external, venue live:test, id live:owner, owner: true}`；as `live:#1` 的没有 `owner` |
| 试用包一边 | `session.respond {to [2, 4], tail}`（4 是假直播包记的） | `events [5…15]`，`turn.started` 的 `triggers [2, 4]` |
| 试用包一边 | 1.5 秒后 `session.interrupt {queued keep}` | `events [17, 18, 19]`（打断的回答、`model.called`、`turn.ended interrupted`） |
| 试用包一边 | `session.note` | `events [20]` |
| 试用包一边 | `session.respond {to [23]}`，假模型调 `stay_silent` | 假模型这次请求的工具里有 `stay_silent`；`tool.result end_turn: true`，这一轮 `completed` |
| 试用包一边 | 再 `respond to [2]` | `already_answered` |

### 验收第 2 条：检查项（实测）

| 项 | 结果 |
|---|---|
| 单元测试 | `voice-engine` 54 个（原来 48），`miyu-voice-trial` 39 个（原来 27），全过（`lv9/unit-final.log`） |
| `cargo fmt --check`（四个 crate） | 过 |
| `clippy --all-targets -D warnings`（引擎、试用包，含 `examples/fake_live.rs`） | 过。第一遍 5 处（例子里两处 `map().unwrap_or`、两处参数传值没用掉、fmt 以后例子里少一个分号），都是这一步新写的代码，改了 |
| `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`（引擎、试用包，加和不加 `--document-private-items`） | 过 |
| Windows 目标（`x86_64-pc-windows-gnu`）`clippy --all-targets -D warnings`（引擎、试用包） | 过（只检查，不链接） |
| 三台 CI | 没有跑 |

### 验收第 3 条：端到端（实测，2026-12-16 01:15 起，`lv9/e2e-all.sh`）

先在改坏会红全部恢复以后重编了测试程序、`miyu-voice-trial` 和 `fake_live`（都比源码新，`grep -a -c LV9_MUT` 都是 0）。每个场景一个独立的数据根 `lv9/sbx-<场景>`，起核心以前脚本印出并核对了 `MIYU_HOME` 在 `lv9/` 下面；都在 `offline.sh`（只有回环网络、看不到真的运行时目录）里跑，声音经 ALSA 的 file 插件录下来，没有出声，麦克风是 `MIYU_TALK_TEST_MIC`。每个场景结束时 `run.sh` 那个 scope 里没有剩下的进程。日志 `lv9/final-<场景>.log`，产物 `lv9/keep/final-<场景>/`。

**三个新场景**

| 场景 | 结果 | 证据 |
|---|---|---|
| `scene` | 通过 | 会话日志：`live:test` 的会话里 seq 3 是主播那一句（`by.id live:owner`、`owner: true`），`turn.started triggers [3]`、`tail` 是 `阿明 just spoke to you.`，回答 3 句、`completed`；`talk:local` 的会话里没有这一句。假直播包收到的事件先后是 `heard`（`to: ai`）→ `round started` → `saying 1` → `said 1 finished` → `saying 2` → `said 2` → `saying 3` → `said 3` → `round ended`。录音里第一句离那句话结束至少 1958 毫秒。假直播包在 T0+36 秒关掉场景（`{}`），之后主播的第二句记在 `talk:local`（seq 3，`talk:owner`），判断是「不确定」（关场景时「对它说」关了） |
| `paid` | 通过 | 付费的一条是 seq 3（`live:u1001`），`turn.started triggers [3]`、`tail` 是 `Text messages arrived.`；假模型第一轮回「谢谢你的礼物！」「祝你今天玩得开心。」，播完以后会话里记了事实 `Your last reply did not say: 样本观众.` 并由它开始了第二轮（`trigger 21`，没有 `triggers`），假模型第二次请求的最后一条消息就是这一句；补的一轮播了「谢谢样本观众！」，没有第三轮 |
| `readout` | 通过 | 文字（seq 3，`样本观众`）在 1797351664.070 记进会话；主播那一句在麦克风文件 20.0 秒处，喂的起点不晚于 1797351650.070，所以开口不晚于 670.070，离文字约 6.0 秒（上限）。这一句的记录是 `Judged { to: Post { id: "T3", from: "样本观众" }, basis: Resemble { ratio: 1.0 } }`，推给假直播包的 `heard` 是 `to: post` |

`readout` 的做法：合成不了真人的声音，所以用录音里主播的一句（`audio16k.wav` 99.11～102.26 秒，LV-5、LV-6 的「一句来回」用的那一句），交进去的文字是这一句在 LV-6 端到端里的识别结果「那今天这期视频主要是请你来体验一下linux系统。」。这一次的识别结果和它一字不差，所以相似度是 1.0（按拼音音节的最长公共子序列占文字的比例，门槛 0.80）。这个场景证明的是「念弹幕」这条规则在真的识别和真的核心上接通了，没有证明识别有误差时还判得出来。

**原来的五个场景（和 LV-6 第二轮并排，都通过）**

| 场景 | LV-6 第二轮 | 这一次 |
|---|---|---|
| 登记 | `enrolled 阿明 (owner) (9481 ms of voice)` | 八个场景都一样 |
| 一句来回：第一句离那句话结束至少 | 2569 毫秒 | 1767 毫秒（主要是认字和假模型的时间在变；同一批别的场景 1640～1958） |
| 句和句之间 | 41、73 毫秒 | 40、70 毫秒 |
| 压低和打断：记号→压低 / →停下 | 510 / 1026 毫秒 | 501 / 1013 毫秒；会话里有打断的记录，听到「……先把安装盘准备好，然后」和没说出来的 4 句；之后插话的人那一句开了一轮、播 2 句（LV-6 也是 2 句，间隔 18543 毫秒，这一次 18679） |
| 短促的一声：记号→压低 / →恢复 | 493 / 1357 毫秒 | 494 / 1358 毫秒；六句都放完，会话里没有打断的记录 |
| 让它停 | 198 毫秒 | 173 毫秒 |
| 没开、没有名字 | 没有声音 | 没有声音；`tail` 是「不确定」那一句 |
| 通知、提示音 | 核心日志 0 条 | 八个场景都是 0 条 |

和上一步不一样的地方只有时间的数（认字、假模型、机器负载在变），行为都一样。

开发时另跑过一遍 `scene`（`lv9/run-scene-1.log`）：主播那一句判成了「不确定」。原因是脚本在 T0+0.6 秒就打开「对它说」，主播 20 秒才开口，「对它说」开着 15 秒没人说话会自己关掉（LV-2 规则 1）。改的是脚本（等到 T0+10 秒再打开），不是代码。

### 验收第 4 条：改坏会红（实测）

44 处，写成「环境变量 `LV9_MUT` 等于编号才生效」（`lv9/mutate.py`），先 clippy、拷一份 `crates/`，打上、编一次测试程序、马上恢复：逐个文件从备份复制、把修改时间设成现在、和备份逐字节比对一致，整个 `crates/` 和打补丁以前拷的那一份 `diff -r` 一致，源码里没有 `LV9_MUT`。再对每个编号跑编好的两个测试程序（`lv9/mutrun.log`）：0 号全过，1～44 号每一处都有测试变红（32、34 号是测试一直等下一批、120 秒超时，算红）。新加的 18 个测试每个都至少被弄红过一次。恢复以后重编，测试程序、`target/debug/miyu-voice-trial`、`target/debug/examples/fake_live` 里 `LV9_MUT` 都是 0 次，并且比源码新。

| 范围 | 处数 | 举例 |
|---|---|---|
| 引擎 | 12 | 文字的行不记发的人、不交给「对谁说」、不交给场控、`Handle::write` 不交；判断不带字；一句没出也记成正常结束、打断记成正常结束、交给场控的句子不数；开始播不记、播完记成被停、场控叫停的不记、没记过开始的也记 |
| 调核心的那一头 | 10 | 主人的身份不跟场所换、别人身份的前缀不换、场景的会话没了照旧重开自己的并重发、行号不对上序号、补上名字不带词、换会话不清行号、补上名字也 `to` 回过的那条、回的行不在了也开始、打断记到现在的会话、不记轮在哪个会话 |
| 场景 | 5 | 别的包也能换和关、说明每次都记、旧会话不取消订阅、关掉不回自己的会话、关掉不清场景 |
| 推事件 | 7 | 对别人说的写成对 AI、没有场景也推、满了丢最新的、一批不设上限、不同名字混在一批、对方出错不记、引擎的记录不交给推事件 |
| 总线的方法 | 10 | 场所和身份不查平台、切换不让引擎停、不关「对它说」、回应不带叫法、别的包也能交文字、行号不交给调核心的那一头、付费的词丢掉、`status` 不带叫法、`scene` 不等引擎就登记、`miyu talk status` 不带场景 |

`main.rs` 里多印的 `scene:` 那一行和假直播包的程序没有单元测试（端到端里看得到）。

### 改了的旧测试

只有一处：`desk/tests.rs` 的 `interruptions_notes_and_refusals` 里 `Work::Unsaid` 加了 `round: 2`（这个变体多了一个字段），期望值没改。另外三个测试模块各加了一行 `mod …;` 挂新的测试文件。引擎这边我新写的两个测试头一遍是红的，原因是我写错了输入（切句要等后面的字才切得出「很久以前。」「第一句。」），改的是测试的输入，不是代码。

### 总线约定里我补充的细节

1. **错误码**：参数不对 `bad_params`；引擎没起来 `not_ready`；别的包占着场景 `busy`（`on` 和 `off` 都是），排着的事满了也回 `busy`；调核心的那一头 20 秒没切完 `timeout`；订阅不上时用核心交回的 `reason`（例如 `session_not_found`）；关场景以后打不开自己的会话 `open_failed`；`write` 没有场景或者不是打开的那个包 `no_scene`。
2. **参数的检查**：`venue`、`owner` 必须是 `live:` 加非空、不超过 128 字节、不带控制字符；`session` 是非空字符串；`notify` 不写或者是非空字符串。`write` 的 `seq` 是非负整数，`from` 是字符串，`text` 不能是空白，`kind` 只认三种，`words` 不写算空的、写了必须是字符串数组（只有 `paid` 用）。
3. **`on: false` 时没有场景**：回 `{}`，不算错。人从 `package.call` 调（没有 `from`）也当成一个调用方，只能关它自己开的。
4. **三个方法引擎起来以后才登记**，`bus.list` 的 `ready` 照它。
5. **`status` 的 `people`**：`[{"name", "owner"}]`，同 `miyu talk status`。
6. **推的事件**：`heard.speaker` 是说话人的写法（登记的名字、`#编号`、`?`），不带「可能」的 `?`；只有记进会话的话才有 `heard`（认不清的没有）。`saying.text` 是念的文字（过了「念得出来」的转换），不是带 Markdown 的原文。`said` 只跟在推过 `saying` 的那一句后面（嘴还没开始播就被叫停的一句两样都没有）。`round` 的 `silent` 是这一轮一句都没交给场控就正常结束（包括调了 `stay_silent`）。`at` 是引擎记这一笔时的 Unix 毫秒。一批只推给同一个名字，等对方回 10 秒。场景没给 `notify` 时什么都不推。

### 我先定了的事（请你看）

1. **切场景用「让它停」打断**：引擎没有现成的「换场景」，用的是 `Control::Hush`（加上 `Address(false)`）。它的副作用是场控的规则：之后 30 秒不开始第 4、5、6 种（普通文字、不确定、安静了很久）。端到端里看得到：`run-scene-1` 的「不确定」那一轮正好在切换后 30.0 秒才开始，`readout` 的普通文字那一轮也在切换后 30.0 秒才开始。付费、点名的文字和对它说的话不受影响。要去掉这个副作用得在场控里加一个不带 30 秒的「切换」事件，这一步不许改场控，所以没做。**推荐**：先这样用；直播开始的头 30 秒普通弹幕不主动回，问题不大；要改的话另开一步给场控加事件。
2. **「回答会被念出来」那一句在场景里记不记**：这个进程里在那个会话记过就不再记，只记在内存里。宿主重启以后场景本来就没了，直播包再交同一个会话时会再记一次。要做到「会话里记过就不记」得翻会话的历史（`view.page`），没做。
3. **每一轮跟着开始它的会话**：切换以前开始的一轮，打断、「听到了哪里」、没说出来的句子都记回旧的会话；切换时行号的表清空，回的行都不在了的轮不开始、直接告诉引擎结束。这一条在场景以外也生效：以前记旁听失败（行号没对上）时，「有人对它说话」那一轮会作为事实照样开始，现在不开始。
4. **补上名字的一轮**：回的是已经回过的那条付费文字，再 `to` 核心会回 `already_answered`（验收第 1 条实测过），所以「当前情况」那一句作为事实开始这一轮。`<words>` 是那几条付费文字带的全部词：场控只说哪一条没说全，不说缺的是哪个词；一条只带一个词时就是缺的那个。
5. **文字的行号**是 `T<序号>`，语音的行号照旧是 `L<n>`。
6. **场景里的会话被删了**：回到宿主自己的会话，场景清掉（推事件也停），那一句不重发；等直播包再交一个。
7. **切换时**旧的会话取消订阅（`unsubscribe`），切回来时重新打开、订阅 `talk:local`。

### 没做成的和要你定的

- 上面「我先定了的事」第 1、2 条（推荐见上）。
- 三台 CI 没有跑；Windows 上只做了 clippy。
- 假直播包的程序在 `crates/miyu-voice-trial/examples/` 下面，CI 的 `clippy --all-targets` 会检查它（只是编，不打包）。

### 复核和定下来的事（协调的一方，12-16）

- 复核：读了 `service/conversation.rs`、`desk/scene.rs` 和清单、登记簿的改动；重跑了 fmt、clippy（引擎、试用包，全部目标）和两个 crate 的单元测试（54、39，全过）；抽看了 `scene`、`paid` 两个场景的日志。`words.rs` 没有改动。
- 「我先定了的事」第 1 条（切场景以后 30 秒不开始普通文字、不确定、安静太久这三种轮）：这一步先这样。它是毛病：直播包一开，头 30 秒不理普通弹幕。下一步给场控加一个「切换」的事件来去掉，那一步可以改场控。
- 第 2 条（宿主重启以后「回答会被念出来」那一句可能再记一次）：先这样，多一条 72 token 的说明，不影响行为。
