# LV-55 五 引擎记的说明带 `keep`（接核心 KF-1）

接着 LV-55 四。核心 `94e8bc15e`（KF-1）：`session.note`、`session.respond` 的每块事实可以带 `keep: true`，压缩、清空以后核心自己补回来
（自动压缩当场补，不会晚一步、不会两份；核心 `docs/zh/dev/extensions.md`「给会话记一直要守的话」、`docs/zh/reference/venues.md`）。

## 先查清的：旧核心收到 `keep` 怎么样

读 `core-src` 的 `git show 94e8bc15e` 和它以前的 `crates/miyu-endpoint/src/responding.rs`：事实的参数 `FactParams` 是
`#[serde(deny_unknown_fields)]`，KF-1 才加的 `keep`。所以 KF-1 以前的核心（项目主人装着的 2026.12.2）收到带 `keep` 的整条回
`bad_params`，什么都不记（不是照收、也不是当没写）。

## 做法（两种核心都对）

`host/desk/standing.rs`：

1. 记说明（自己的会话新造时、场景开时、清空压缩以后要补时、认识的人改了时）一律先带 `keep`。核心收了，记下「核心认常驻」，带
   `keep` 记过的会话以后看到 `context.compacted` 不再自己补（不然两份）。
2. 核心回 `bad_params` 的，去掉 `keep` 照原样再记一次，记下「核心不认」，以后都不带；清空、压缩以后照 LV-51、LV-53 自己补。
3. 推给场景的 `cleared` 事件两种核心都照旧推（直播包那一头还靠它）。
4. 认识的人改了（登记、改名、改描述、删人、标主人）：核心认常驻的，现在的群会话（场景）里用同一个 `kind` 再记一块带 `keep` 的人名
   那一句，当场换掉（LV-33 里「描述改了要到下一个新会话才告诉 AI」在新核心上去掉了）；不认的照旧等下一个新会话。语音助手自己的
   主人私聊不记人名（LV-55 二）。

已知的边：核心认常驻以前造的会话（升级以前的旧会话）里原来那几块不带 `keep`，找回来以后头一次清空、压缩时自己补一次（这次带上
`keep`），以后就交给核心了。

## 测试

- `host/desk/tests/lines.rs`：`a_cleared_main_line_gets_its_notes_again_and_the_scene_hears_of_it` 改成在不认 `keep` 的核心上（假核心
  对带 `keep` 的回 `bad_params`）；新加 `notes_are_kept_by_a_core_that_knows_keep_and_noted_again_by_one_that_does_not`、
  `a_changed_people_sentence_replaces_the_kept_one_at_once`。
- `host/desk/tests/people.rs`、`host/desk/tests/home.rs`：记的事实带 `keep`。

## 端到端

实验目录 `lv55/notes.md`、`lv55/e2e/`。新编的核心（`94e8bc15e`）：`cleared`（自动压缩、人压缩、清空）、`twice`；系统里装的核心
（2026.12.2，没有 KF-1）：`cleared`。结果见下面。

### 结果（实测，2026-12-17）

| 核心 | 场景 | 看到的 |
|---|---|---|
| 新编的 `94e8bc15e` | `cleared` | `cleared` 推了三次（`auto`、`manual`、`clear`）；自动压缩那一轮的主请求里语音的说明 1 份（LV-53 时 0 份：补记晚了几毫秒）；人压缩、清空以后各 1 份；会话日志里核心补回来的那几块带 `keep`、记成语音助手 |
| 新编的 `94e8bc15e` | `twice` | 人压缩、自动压缩、人压缩挨着，「两份吗」那一条的请求里说明 1 份（LV-53 时 2 份） |
| 系统里装的 2026.12.2 | `cleared` | 头一回带 `keep` 被拒（`bad_params`），记录里一笔 `keep supported: false`，去掉 `keep` 重记；之后的事实都不带 `keep`；自动压缩以后照 LV-53 自己补（那一轮主请求里 0 份，同以前），推 `cleared`（`auto`）。人的头的 `session.compact`、`/clear` 在这个核心上回 `session_not_found`（2026.12.2 没有 VL-4，人的头动不了这个直播会话），所以人压缩、清空这两步没走成 |

核心的会话说它没起真核心跑过 KF-1：这里在真核心上（新编的、假模型）看到的和文档写的一样：自动压缩当场补、不两份、补的那块
带 `keep`、记成原来的包。没有看到出入。
