# Ctrl+O 工具视图的性能：预热缓存与即时打开

`crates/zeroth-ui/src/ui/transcript.rs`、`crates/zeroth-app/src/app/turn.rs`、
`src/tui/bootstrap.rs`、`src/tui/view.rs` 与
`scripts/smoke/phases/048-ctrlofast.sh` 引用这一页（`docs/ui/tool-view-performance.md`）。

## 冻结的前缀

`TranscriptCache` 为历史里的每一项冻结一段已渲染的行，于是打开 Ctrl+O 的代价是
**O(viewport) 而不是 O(history)**（`crates/zeroth-ui/src/ui/transcript.rs`）。缓存关闭后
**有意保留**：它冻结的前缀让下一次 Ctrl+O 能即时打开，而循环底部的 `transcript.warm`
随着每一项提交持续往里追加（`src/tui/view.rs` 的 `toggle_tool_view`）。

## 预热在循环底部做

`after_iteration` 预渲染这一轮提交进 transcript 缓存的内容（`src/tui/bootstrap.rs`）：
什么都没变时只是几次整数比较，有新项时每个新项做一次语法高亮，`/resume` 换进整份历史的那
一轮则预热整份。**在边界付这个代价**，才使 Ctrl+O 按键本身即时。打开的那一刻
`enter_overlay` 只排队屏幕切换（`scripts/smoke/phases/048-ctrlofast.sh`）。

工具在 transcript 里是**展开**的（内联折叠的只是 peek），见 `docs/tools/parallel-tools.md`。

## 与上下文视图的分工

同一循环底部还同步 `/context` 页面重算这一轮改变的东西（工具回合落地、server 连接）——
页面关闭时什么都不做（`docs/architecture/context-usage.md`）。后者读的是用量，这里冻结的是
已渲染的行。

## 测试对应

`crates/zeroth-ui/src/ui/tests/transcript.rs`、`tests/layout.rs`；
`scripts/smoke/phases/048-ctrlofast.sh`（含三段各约千行编号 HTML 的 rollout，验证预热且原子
打开）。
