# LV-84 直播里，AI 刚说完接着说的一句，不当成一定是对它说的

> 2026-12-25 起由 LV-91 替下：场控（`voice-floor`）、「对谁说」、宿主的 `writing/` 都已经删掉，下面说到它们的地方不再作数。现在什么时候听、想、说、做，规则写在 `crates/voice-turn/src/lib.rs` 开头。

## 为什么

项目主人（2026-12-24）：「我回了他还要附和一句」。AI 说完以后 8 秒里（它问了问题的 15 秒）人说的话，判成 `To::Ai`、`Basis::Reply`，开轮时告诉模型「<名字> just spoke to you.」，它几乎都接。这一天的直播里这样判的 81 句，开了 66 轮，54 轮出了声，里面不少是主播在对观众说话。

## 改什么

- 只在场景里（直播这类）：这一轮回的话全都是因为 `Basis::Reply` 判成对 AI 说的，「当前情况」换成（照样包在 `<turn-note>` 里，名字照 `ADDRESSED` 那样处理）：

```text
{name} spoke right after you did, perhaps to the viewers and not to you. Calling stay_silent keeps you silent this turn.
```

- 里面有一句是叫了名字的、按键以后说的（别的 `Basis`），照旧「just spoke to you.」。
- 什么时候开轮、打断、并进去都不变，只换这一句。平常用唤醒词的对话不变。
- `docs/prompt-ledger.md` 加一行，量 token。

## 量过的（`opencode-go/deepseek-v4.1-flash`，他平常用的人格，16 题各 1 遍，现编）

| 「当前情况」 | 对观众说的，AI 出声 | 追问 AI 的，AI 出声（该回） |
|---|---|---|
| 现在的 | 8/8 | 8/8 |
| 照「不确定」那一句 | 5/8（1 次把 `Stay silent this turn.` 当成话写了出来） | 8/8 |
| 上面这一句 | 5/8 | 8/8 |

## 验收

1. 场景里：只有接话的一句、接话的和叫了名字的混着、按键以后的，各带哪一句都有测试；不在场景里照旧。
2. LV-83 重来的一轮照最后留下的那几句算。
3. 改坏证明：场景里照旧带「just spoke to you.」。
4. 门禁照旧；端到端跑碰得到的几场；编发布版，拷到 `~/.cache/miyu-live-lab/dist-1224/voice-assistant/bin/`（不要碰 `lv75/pkg`，模拟直播正在用）。

## 结果（帮手，2026-12-24）

做完。补丁是草稿目录的 `lv84.diff`（15 个文件，对 f2eb82a；其中一个是订正 LV-83 的结果，见下面）。

### 怎么做的

- 引擎记一行时多带一个「只因为接 AI 的话」（`Line` 的 `reply`，照 `Basis::Reply`），宿主把每一行记成三种：不是对 AI 说的、只是接话、叫了它（名字、按键）。
- 开轮写「当前情况」时（`desk/core.rs` 的 `tail`）：在场景里、这一轮回的几行里有接话的、没有一行叫了它，用新的一句（`words.rs` 的 `RIGHT_AFTER`）。场控、`to`、`direct` 都没有动。
- 看的是这一轮回的全部几行：LV-83 重来的一轮，前一句当过触发、不在 `to` 里，也算；还在等主线的一轮又并进来一句，写的时候照两句算。
- `docs/prompt-ledger.md` 加一行：32 加上说话人的写法（例 `阿明` 34，连标记）。

### 验收

1. 过：`in_a_scene_words_right_after_the_ai_may_be_for_the_viewers`、`a_round_with_one_line_that_called_the_ai_is_spoken_to_it`（先接话后叫名字、反过来都有）、`outside_a_scene_words_right_after_the_ai_are_still_for_it`；叫名字、按着「对它说」、把握不够的在引擎里各不带记号：`a_line_that_only_follows_the_ai_is_marked`。
2. 过：`a_round_started_over_counts_every_line_it_answers`、`a_line_that_joins_a_waiting_round_counts_too`。
3. 改坏证明，6 处都变红，改回来都核对过：

| 改坏 | 变红 |
|---|---|
| 场景里照旧带「just spoke to you.」 | 3，`in_a_scene_words_right_after_the_ai_may_be_for_the_viewers` 等 |
| 不看在不在场景里 | 1，`outside_a_scene_words_right_after_the_ai_are_still_for_it` |
| 有一句叫了它也换 | 3，`a_round_with_one_line_that_called_the_ai_is_spoken_to_it` 等 |
| 并进来的一句不算 | 1，`a_line_that_joins_a_waiting_round_counts_too` |
| 引擎把对 AI 说的都记成接话 | 2；都不记 1，`a_line_that_only_follows_the_ai_is_marked` |

4. 过：fmt、clippy（本机和 Windows 目标）、doc（公开的和带私有项的）、整仓测试 826 条。端到端 8 个场景：`after`（新加的）、`both`、`look`、`scene`、`correct`、`unsure`、`roundtrip`、`recall`，念了什么都和 LV-83 那一遍逐个比过。`after`：主播第二句判成接话（`Reply`），送给模型的是新的那一句，没有「just spoke to you」。发布版 21:28:42 编好，已拷。

原来的测试：`one_full_exchange_calls_everything_in_order` 的期望里多了新字段（`reply: false`），别的没有动。

### 端到端里修了一处假模型

一轮被打断、马上重来，两轮的「只回这几条」会在同一条消息里，假模型照了前面那一块，以为只有头一句，回了空的。核心第一轮有没有带这一块看时机，所以 `both` 有时过有时一句不念。改成照最后一块（`tools/e2e/fake_chat_talk.py`），`both` 重跑三遍都对。`recall` 也有一次请求受影响，重跑念的是对的；那一遍少开了一轮「不确定」：主播那句话刚好在 AI 出声前 5 毫秒认出来，照场控原来的规矩作废，和这次的改动无关。退出码是 0 只说明脚本跑完了，不说明念对了。

### 要知道的

- 「不确定」的一句加上接话的一句（不确定的那一轮重来）：没有一句叫了它，用新的一句。施工单没有写到这一种。
- 主播确定的接话照旧带 `direct`（按会话的权限运行，也不受一轮说多久的限制）：施工单只换这一句，没有动。
- 看到没有改的：「不确定」开的一轮还在等主线的时候，又来一句叫了名字的，并进去以后「当前情况」照旧是「不确定」那一句，它可能选择不说。
- 真模型上只有施工单里量过的那 16 题；这次没有再量。
