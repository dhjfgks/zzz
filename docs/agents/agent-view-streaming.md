# 子代理会话视图的流式与落定

在花名册里对某个代理按 Enter 打开它的会话视图后，它的回复、思考、工具单元格
要**流进这块视图**，而不是主会话。实现全部在边界层：`src/tui/agent.rs`
（`on_agent_event`、几个 settle helper）、`src/tui/conversation.rs` 的三张时钟表，
纯簿记在 `crates/zeroth-kernel/src/agents/mod.rs` 的 `RunRecorder`。

## 事件驱动，不靠手工清单

`on_agent_event` 判断哪些事件要 flush 文本缓冲时，问的是 `AgentRun::will_flush_segment`
——即这次事件在 run 的 fold 里**实际**记下了什么，而不是边界另抄一张事件名单。
那份手工名单曾经漏掉 `HookNote`（它的分支会 flush 缓冲）：一次 `SubagentStop`
续跑把被扣住的回复尾巴从屏幕上丢掉，还让 `agent_render` 攥着一段已不存在的缓冲
前缀，续跑的下一条 `Chunk` 又照着这个前缀提交，视图就此错乱。问 fold 自己的答案，
既不会落后于新的解析事件，也与重建视图时问的是同一个问题——这正是两者一致的
保证。文件工具把 `write`/`edit` 改成两文本的 `ToolAnswered` 时，主视图的分支改了、
这里没改，子代理的文件单元格只进 transcript 不显形，只有 resize 重建后才出现，
就是同一类问题（`src/tui/agent.rs`，报告的问题）。

## 三段缓冲，各自的提交者

一个代理轮次有三样东西要落定：**打开的思考段、正在流的文本、正在跑的调用**。
`AgentRun::interrupt` 在纯逻辑层把三者一起收尾，但前两样各有自己的提交者，
裸调 `commit_agent_tail` 不会触发它们——否则落定代理的半截回复丢掉被扣住的尾巴，
`agent_render` 也留着旧前缀。所以边界用 `flush_agent_segment` 统一处理：把
`agent_render.finish` 的结果 `insert_before` 进 scrollback，补一空行，再 reset。

`ThinkingStart` 单独判断：`opening` 只在显示开关打开时为真（`/settings` 的
**Hide thinking** 按段读取，和主会话一样），这个门在边界层。

## 落定有三扇门，都走同一个 helper

- 花名册上的 `x`（`stop_agent`）；
- 主回合的 backend `Error` 分支；
- Esc 中断。

后两者通过 `App::resolve_live_agent_group` 把前台代理组一起中断，其中某个成员
可能正是屏幕上那份对话。这些落定**自己不产生事件**，所以会话视图的预折叠工作
必须在这些调用点显式做：`begin_turn_agent_settle` / `finish_turn_agent_settle`
（`src/tui/actions.rs`、`src/tui/stream.rs`）。`begin_local_agent_settle` 处理没有
事件携带的本地落定，返回已落定的条目数交给上层提交。中断时若没开代理视图，
这一片是 no-op（常见情况）；在代理视图内按 Esc 则是离开视图，不会走到这里。

**先 reseat 再 commit**（不变量 3）：单元格落位时 strip 会失去 live 块的行，
盒子不能从底部浮起来（`docs/ui/overlay-repaint.md`）。

## 三张时钟表

都在 `Conversation`，都是 per-agent 的主会话时钟孪生：

| 表 | 起点 | 用途 |
| --- | --- | --- |
| `agent_clocks` | 代理启动 | 花名册的已运行秒数 |
| `agent_thinking_clocks` | `ThinkingStart` | 视图状态行的 `Thinking for Ns`，及该段的墙钟 |
| `agent_command_clocks` | 调用的 `ToolStart` | 注入 `AgentRun::command_elapsed`，视图里 `bash` 尾巴的 `+N lines (Ns · wait …)` 从**调用自己**的起点算，不是代理的运行时长 |

第三张表**不在解析路径上删除**：哪些时钟仍有效由每次花名册 tick 从 run 自己的
队列推导（`tick_agent_roster`），没有前台调用的代理会失去条目。这样任何一条
落定路径都不必记得清理它。

## 离线怎么驱动

dummy 后端也挂着 subagent 注册表：`agent-stream` demo 把生成的代理回合直接投到
agent 通道上，这是离线驱动代理视图的唯一办法。每块之间的节奏由
`ZEROTH_CHUNK_DELAY_MS` 控制（`docs/ui/slow-stream.md`）。

## 测试对应

- 落定与缓冲：`src/tui/agent.rs` 的 `flush_agent_segment` /
  `begin_local_agent_settle` 及其单测；
- 事件 fold：`crates/zeroth-kernel/src/agents/tests.rs`
  （`the_run_recorder_keeps_what_the_agent_said_before_more_work`、
  `a_report_lists_each_update_where_the_agent_said_it`）；
- 端到端：`scripts/smoke/phases/144-agentprogress.sh`。
