# 子代理会话视图的流式与落定

在会话条上选中某个代理的标签并按 Enter 打开它的会话视图后，它的回复、思考、
工具单元格要显示在这块视图里，而不是主会话。实现全部在边界层：`src/tui/agent.rs`
（`on_agent_event`、几个 settle helper）、`src/tui/conversation.rs` 的三张时钟表，
纯簿记在 `crates/zeroth-kernel/src/agents/mod.rs` 的 `RunRecorder`。

## 事件驱动，不靠手工清单

视图每帧从被查看 agent 的 `AgentRun` 历史**整帧重绘**（`src/tui/view.rs` 的
`frame_history`、`update_full_stream_lines`），因此 `on_agent_event` 只做一件事：
把事件折叠进 `AgentRun`。它判断哪些事件要落定思考或文本时，问的是事件在 fold 里
**实际**记下了什么（`AgentRun::will_flush_segment` 等），而不是边界另抄一张事件
名单。

那份手工名单曾经漏掉 `HookNote`：一次 `SubagentStop` 续跑把被扣住的回复尾巴从
屏幕上丢掉。文件工具把 `write`/`edit` 改成两文本的 `ToolAnswered` 时，主视图的
分支改了、这里没改，子代理的文件单元格只进 transcript 不显形，只有 resize 重建
后才出现——整帧重绘让这一类问题不再可能发生，因为屏幕与历史永远走同一条渲染。

## 三段缓冲，各自的落定点

一个代理轮次有三样东西要落定：**打开的思考段、正在流的文本、正在跑的调用**。
`AgentRun::interrupt` 在纯逻辑层把三者一起收尾；边界只为没有事件携带的本地落定
补上时钟记录：

- `begin_local_agent_settle(id)`：名册的 `x`、`agentkill` 的本地落定；
- `begin_turn_agent_settle()`：主回合的 backend `Error` 与 Esc 中断带走前台组时，
  先落定被查看 agent 的思考阶段（`src/tui/actions.rs`、`src/tui/stream.rs`）。

`ThinkingStart` 单独判断：`opening` 只在显示开关打开时为真（`/settings` 的
**Hide thinking** 按段读取，和主会话一样），这个门在边界层。

## 红色错误通知

`AgentRun::apply` 的 `StreamEvent::Error` 只记录 `run.error`，不往 transcript
补一项——与主会话一致（主会话的 `fail_stream` 会把通知记进历史）。因此
`frame_history` 在渲染被查看 agent 的已提交历史与部分回复之后，把
`run.error` 补成一行 `Role::Error`；旧提交路径的顺序（已解析单元格、部分回复、
红通知）因此保持不变。续跑从 `run.reopen()` 清掉该字段，下一帧自然消失。

## 落定有三扇门，都走同一个 helper

- 会话条上的 `x`（`stop_agent`）；
- 主回合的 backend `Error` 分支；
- Esc 中断。

后两者通过 `App::resolve_live_agent_group` 把前台代理组一起中断，其中某个成员
可能正是屏幕上那份对话。这些落定**自己不产生事件**，所以会话视图的预折叠工作
必须在这些调用点显式做（`begin_local_agent_settle` / `begin_turn_agent_settle`）。
中断时若没开代理视图，这一片是 no-op（常见情况）；在代理视图内按 Esc 则是离开
视图，不会走到这里。

## 测试对应

`crates/zeroth-app/src/app/tests/agent.rs`、`crates/zeroth-ui/src/ui/tests/agent.rs`
与 `scripts/smoke/phases/095-agentstream.sh`、`101-agenttab.sh`、`146-toolgroups.sh`。
