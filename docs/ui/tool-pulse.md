# 工具圆点的脉动：相位，不是测量值

`crates/zeroth-ui/src/ui` 的 tool / reasoning / file_cell / theme、`crates/zeroth-app/src/app/status.rs`
与三个 smoke 相位引用这一页（`docs/ui/tool-pulse.md`）：运行中工具单元格的圆点怎么闪。

## 是相位，不是秒数

`Conversation.clocks.loop_start` 是事件循环启动时刻——它作为**动画相位**的 epoch
（`App::set_pulse`），从不清除：一个单调时钟，使同一回合的工具单元格与代理树保持同步，
后台代理的 live cell 在回合之间也继续动。它**没有任何地方显示为数值**（`src/tui/view.rs`
的 `set_pulse`）；那是相位，不是耗时。

不要和真正的时钟混：`command_start`（当前运行命令，在 `ToolStart` 设置）驱动单元格里的
`(Ns)` 与延迟出现的 Ctrl+B 提示（`docs/ui/tool-streaming.md`、`docs/tools/background.md`）；
`turn_start`、`thinking_start` 各管状态行。

## 怎么闪

运行中的圆点用权限提示的灰色（不再是蓝色），在 live region 里**闪**：可见约半秒，然后被
同宽的空格替换，同时表头文字守住自己的列——像 Claude Code 的运行点。重点不是颜色，是
**运动**，单元测试观察不到运动（`scripts/smoke/phases/057-pulse.sh`）。

Ctrl+O 里折角行/圆点是静止的（那里缓存签名不带时钟），流式条里随帧闪
（`docs/ui/tool-streaming.md`）。子代理的进度更新说"在它说话时"，smoke 断言里**故意把圆点
从 needle 里排除**，因为它会闪（`scripts/smoke/phases/144-agentprogress.sh`）。

## 测试对应

`crates/zeroth-ui/src/ui/tests/tool.rs`、`tests/reasoning.rs`、`tests/agent.rs`；
`scripts/smoke/phases/057-pulse.sh`、`066-thinking.sh`。
