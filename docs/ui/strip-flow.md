# Strip flow：流式条的底部锚定与溢出回流

这一页记 live region 里那条唯一有弹性的流式条（strip）怎么取舍行，被 `layout.rs`、
`live.rs`、`view_flow.rs`、`docs/ui/full-screen.md` 与
`scripts/smoke/phases/106-stripflow.sh` 引用。

## 底部锚定，头部进 scrollback

strip 的内容长过分配给它的行数时，它保留**最后**几行——最新的流式行、`+N lines` 页脚、
状态行——头部则通过 `ui::view_flow` 的 strip 分支进入 scrollback，**而不是被丢弃**
（`render_strip`）。一切放得下时这是一次无操作的重排，那是任何有余量的终端的常态。

从前 strip 是 live region 唯一的弹性子项，放不下的行直接丢：短终端上，一个运行中的命令
先丢 `+N lines (Ns)` 页脚和 ctrl+b 提示，再丢输出，再丢头部，最后连 spinner 状态行也没了——
全都找不回来（`scripts/smoke/phases/106-stripflow.sh`）。

## `strip_paint_rows`

`strip_paint_rows(app, width, term_height)` 取对话视图里流式条实际分到的行数，是
`live_layout` 的第一片，也是 `render_live` 传下去的数（`crates/zeroth-ui/src/ui/layout.rs`）。
替换式视图走 `view_split`，不在此列。

`strip_lines` 请求 `strip_rows(has_status, preview_n, hang_rows) + queued_rows + toast_rows`
行，所以 `live_height` / `live_layout` 预留的和这里画出的**天然一致**。`preview_n` 取内容的
完整诉求——被挤压的区域里 strip 会比它的 rect 更高，底部锚定于是掉头，而掉落的头由
`view_flow` 提交进 scrollback。

## 预留宽度 = 绘制宽度

报告的问题：live 区域高度按**全屏宽度**预留，却按更窄的宽度绘制，于是 thinking block 折出
的显示行比预留多一行，底部锚定流保留了最新的行、丢掉 `● Thinking…` 开头
（`src/tui/view/tests.rs`）。侧栏删除后 live 区域就是全屏宽度，但测试仍锁住"预留宽度 =
绘制宽度"这条边界决策，防止将来再出现第二种宽度（`docs/ui/full-screen.md`）。

## 测试对应

`src/tui/view/tests.rs`、`crates/zeroth-ui/src/ui/tests/view_flow.rs`、`tests/reasoning.rs`、
`scripts/smoke/phases/106-stripflow.sh`。
