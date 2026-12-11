# 并行工具批次：一起宣布，逐个落位

模型可以一口气要一批工具调用（`StreamEvent::ToolBatch`）。TUI 把整批一起登记为
`Waiting`，每个调用随后从 `Waiting` 变成 `Running`——全部保持 live，直到各自的
调用结束才落位。底层在小工作池上跑，让几个慢命令重叠执行而不是累加，携带与
串行路径相同的分类器日志和 secret 展开（`crates/zeroth-kernel/src/backend.rs`）。

## 界面形状

一批到达时，先 `flush_segment` 把前面的助手正文收进历史，让单元格落在它
后面，然后把批次作为 `Waiting` 登记进 live 区：所有调用一起出现，排队中的显示
`⎿ Waiting…`。批次在历史里保持 live，整帧绘制时与流式区域一起呈现。每个
`ToolStart` 再把队首条目从 `Waiting` 转成 `Running`（`src/tui/stream.rs`）。

`Ctrl+O` 的全屏工具视图里，每个工具显示**完整**输出（内联折叠的 peek 只留最后
几行，`docs/ui/tool-view-performance.md`）。

每批带一个 `batch` id，`next_batch` 计数器保证不同轮次的批次不会被并进同一个
单元格——恢复滚动区与之后任何重建因此得到同样的分组
（`crates/zeroth-app/src/app/mod.rs`、`tool_group.rs`）。这个机制早先服务于 MCP
批次，现在对任何工具批次都一样（`docs/tools/mcp.md`）。

## 中断一批

Esc 落在一个并行批次中间时，**每个**调用——正在跑的和还在等的——都留下一个红色
单元格：屏幕上、重建之后、以及下发上下文里都是这样
（`scripts/smoke/phases/123-batchinterrupt.sh`）。

## 已知变量不触发技能选择器

一批调用里的参数若含 `PATH`、`HOME` 之类（严格大写），不要与输入框里的 `$`
选择器混淆——那是 composer 的规则（`docs/input/skill-mentions.md`）。

## 测试对应

- `scripts/smoke/phases/038-parallel-batch.sh`（三调用批次，第一个跑时另两个是
  暗色 `⎿ Waiting…`，并 tail 运行中那个的输出）；
- `scripts/smoke/phases/123-batchinterrupt.sh`；
- `crates/zeroth-app/src/app/tests/tools.rs`、`tests/turn.rs`。
