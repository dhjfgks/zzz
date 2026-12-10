# 请求体大小：那 10 秒不是模型慢

用户报告：每次回复完再发一句，要等大约 10 秒才有第一个字，怀疑是代码。查下来的
结论是**上传**，不是 provider 的 prefill，也不是缓存失效。

## 证据

1. **缓存是命中的。** 一个真实的 13 MB 会话（`~/.zeroth/sessions/…`）里最后十几条
   `usage` 记录：`input` 57–59 万 token，`cached` 57.4–58.7 万——命中率约 99%。
   所以"没用上 prompt caching"不是原因。
2. **每次请求都要把整份上下文重新上传。** Chat Completions 是无状态的：缓存只省
   模型侧的 prefill，**不省网络上行的字节**。同一个会话折叠前，派生上下文里的
   工具输出合计 **2.13 MB**，加上消息约 **2.15 MB**。
3. **2.15 MB 在 2 Mbit/s 的上行上就是 8.6 秒**；家用/办公宽带的实际上行常在
   1–3 Mbit/s，于是"大约 10 秒"完全对得上。第一字节要等整个请求体传完才会来。

## 为什么之前没被折叠掉

旧规则只折叠**单条超过 4 KiB**、且又老于最近 5 轮的输出。真实会话里 1100 多轮
工具调用，大多数是几百字节到 3 KiB 的小输出——**一条都不折**，于是它们加起来
变成两兆。规则是"挑大的"，而问题在"数量多"。

## 现在的做法：按轮次分层折叠

`crates/zeroth-kernel/src/agent.rs` 的 `prune_old_tool_results`，只作用于**本次请求
的视图**，历史与 rollout 原样不动：

| 距末尾的轮数 | 内容 |
| --- | --- |
| 0–5 | 原样（正在排查的东西，细节都在） |
| 6–20 | 头 512 字节 + 尾 256 字节，中间标出省略字节数 |
| 20 轮以前 | 只留开头 160 字节 |

按**距末尾的轮数**取样，而不是按体积挑：折叠集合必须随上下文增长**单调扩张**，
否则同一个老条目有时折、有时不折，前缀缓存每次都要重算。测试
`older_tool_outputs_are_folded_in_tiers_so_the_request_stays_small` 同时钉住分层和
单调性。

同一套分层也作用于另外两块过去一直原样重发的内容：

- **assistant 的 `tool_calls[].arguments`**（`write`/`edit` 的整份文件内容、
  bash heredoc）。参数只折其中的长字符串值，JSON 结构与路径/命令名等短字段
  原样保留——Anthropic 的 `tool_use.input` 会直接解析它，非法 JSON 会静默
  退化成 `{}`。触发预算也把参数算进去：只看工具结果时，"结果很小、参数很大"
  的会话永远不会启动折叠。
- **同一回合内回放的 Chat 推理**（`reasoning_content` / `reasoning_details`）。
  老的 `Text`/`Details` 按同样的年龄清掉；Anthropic 的签名 thinking 块与
  Responses 的加密推理条目必须原样回放，永不折叠。

在 179 个会话的持久化 rollout 上模拟：只折工具输出时，剩余请求字节里仍有约
**64% 是工具参数**；最坏会话折叠后约 2.42 MB，其中 1.74 MB 是参数。这正是
参数折叠补上的缺口。按同样的规则折完参数后，最坏会话降到约 1.35 MB——剩余
的大头是几百轮累积下来的**短参数**（路径、小命令），它们每一轮都原样重发。

只看**工具输出**这一层时，同一个会话上的模拟结果：

```text
rounds=1120  old_total=2,132,761  new_total=210,963  messages=16,586
request before ≈ 2.15 MB -> after ≈ 0.23 MB
```

即工具输出本身约降到原来的 **1/9**，2 Mbit/s 上行下 8.6 s → 0.9 s。加上参数和
推理之后，整份请求的实际上限以上面的 1.35 MB 为准。

## 自己量一下

```sh
ZEROTH_TIMING=1 zeroth        # 写 <tmp>/zeroth-timing.log
ZEROTH_TIMING=/tmp/t.log zeroth
```

每个**对话请求**（工具循环里的每一轮、重试的每一次尝试、`/compact` 的摘要
请求）都会多一行；人类回合开始时另有一行消息数：

```text
2026-12-08T… request.messages: 1180
2026-12-08T… request.context-bytes: 231,004
```

`request.context-bytes` 是请求体的精确 `Content-Length`：`OpenAiClient` 在
发送前把算好的长度交给边界层的观察者（`with_request_observer`），因此它包含
消息文本、工具参数与图片，而不是某几条消息的文本长度。`request.messages` 只在
人类回合开始时记一次，是那一刻的上下文条数。字节数应当随会话增长而变缓；
如果它重新长到兆级，说明折叠没生效或者这一轮真读了几兆东西。

## 还能再小的地方（未做）

- **老轮次的短参数**：折长字符串之后，几百轮累积的路径/小命令仍是几百 KB。
  下一步要么把整段旧调用压成摘要，要么走 provider 侧会话状态（下一条）。
- **图片附件**：每张按 `data:` URL 内联，一张 1080p 截图的 base64 就有几 MB。多次
  粘贴的会话里这可能比文本还大。做法应当是"同一张图只发一次"（按内容哈希去重），
  而不是每回合重发。
- **provider 侧会话状态**：OpenAI Responses 的 `previous_response_id` 之类可以
  **不重发历史**，那才是根治。要走这条路，上下文派生、回溯、`/compact` 都要跟着
  改，代价不小，先记在这里。
- **压缩阈值**：`auto_compact` 目前是窗口的 90%。上下文在 50%–90% 之间的长会话
  上传量已经很大；降到 70% 能更早把体积压回去，但会牺牲一点历史。

## 测试对应

- 分层与单调性：`crates/zeroth-kernel/src/agent/tests.rs`
  （`older_tool_outputs_are_folded_in_tiers_so_the_request_stays_small`）。
- 参数折叠保持合法 JSON、分层与单调：
  `old_tool_arguments_are_folded_in_tiers_and_stay_valid_json`（同文件）。
- 只折 Chat 推理、保留签名/加密块：
  `old_chat_reasoning_is_dropped_but_signed_blocks_survive`（同文件）。
- 旧的"只折大输出"规则：同文件
  （`prune_old_tool_results_folds_only_older_large_outputs`）。
- 请求大小探针：`crates/zeroth-providers/src/openai/tests.rs` 的
  `a_request_observer_sees_the_exact_body_length_before_the_send`；接线在
  `crates/zeroth-kernel/src/backend.rs` 的 `with_request_observer`，调用方是
  `src/tui/models/backend.rs` 与 `src/tui/models.rs`（compact）。
