# 代理视图量表的 bug 记录：量的是代理，不是主代理

这一页记一个已修复的回归，供 `crates/zeroth-ui/src/ui/tests/footer.rs` 的
`an_agent_session_view_gauges_that_agents_own_context` 引用。完整的行为说明在
`docs/agents/agent-context-gauge.md`。

## 现象

打开一个子代理的会话视图，footer 读的是 `23.7k/1M`——主代理的上下文与窗口——
而花名册那一行明明写着代理自己已经用了 64.9k。量表跟着**会话**走，没跟着
**屏幕**走。

## 修法

`App::context_usage_window` 按 `viewed_agent()` 选分母：有被查看的代理就取它的
窗口，否则取会话的。分子由 `AgentRun.context_used` 提供——代理自己的 transcript
按主会话同一条规则算出的上下文大小（`docs/architecture/token-estimate.md`）。
`src/tui/models.rs` 在切进代理视图时用 `sync_agent_view_context` 把窗口注入，
`crates/zeroth-app/src/app/agent.rs` 的 `set_agent_context_window` 负责收下。

## 测试对应

`crates/zeroth-ui/src/ui/tests/footer.rs` 的
`an_agent_session_view_gauges_that_agents_own_context`：主会话设一个窗口、流一些
输入，再打开代理视图，断言 footer 的 meter 段用的是代理的用量与它自己的窗口。
端到端在 `scripts/smoke/phases/111-agentgauge.sh`。
