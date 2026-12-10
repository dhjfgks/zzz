# 带门禁的子代理：权限提示跟着屏幕上的会话走

`subagent`（`docs/agents/agent-tool.md` 的 `agent` 工具）启动的代理可以在自己的
回合里请求工具。当它请求一个需要授权的命令时，权限提示针对的是**屏幕上正在看的
那份对话**：在主视图里，提示归主会话；打开某个代理的会话视图后，提示归那个代理。
`scripts/smoke/phases/098-agentperm.sh` 端到端钉住这条。

## 端到端形状

dummy 的"subagent permission demo"在一个 general-purpose 代理里依次跑两条带门禁的
Bash 调用。父单元格的行以 `Agent(` 开头，嵌套命令在它下面显示为 `Bash` 单元格，
每条在 `⎿` 行上给出摘要。权限提示出现时，必须写清楚是哪一层在请求——不能把代理
的命令说成主会话的命令（`docs/state/permissions.md`）。

## 与主会话的门禁无关

每个代理有自己的权限上下文：主会话的 allowlist 与模式不自动替代理的决定；代理
视图里的提示、Esc、以及"本次会话不再问"都作用于那个代理。子代理的类型定义可以
固定模型（`docs/agents/agent-context-gauge.md`），但门禁来自会话的规则。
