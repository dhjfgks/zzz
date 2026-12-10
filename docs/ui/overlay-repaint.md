# Overlay 重绘：diff 基线、静默帧与离开时的补绘

这一页记 alternate screen 上 overlay 的重绘规则，被 `term.rs`、`src/tui/view.rs`、
`docs/research/tui-rendering.md`、`docs/slash-commands/diff.md` 引用。

## 两张基线，不能混

- `baseline`：**内联** live region 的上次 buffer，让几何相同的后续 `draw` 只发变化的单元格
  （一次单字符编辑只传几个）。任何把它下面的屏幕内容移走的事都会让它失效：`insert_before`、
  `reflow`、overlay、resize。
- `overlay_prev`：**alternate screen** 上上次画的帧，`draw_overlay` 的 diff 基线。每次进入、
  退出、写入失败都会丢弃它——这些操作让 alt screen 处于旧基线不再描述的状态。

overlay 的进入/退出会有意清掉 `baseline`（两者在不同屏幕、不同区域）。

## `Unchanged`：静止的页面在传输线上静默

`overlay_paint(baseline, next)` 是纯函数（`src/term.rs`）：与上一帧 diff，只有变化的单元格
到达终端。**没有变化且光标已在正确位置时一个字节都不发**——没有单元格、没有同步更新、
没有光标转义。

为什么更迫切：从前 overlay 每帧全量重绘，而回合在其下流式传输时循环每秒最多调度 120 次；
鼠标选择区域内的单元格被**写入**时（不是内容变化时）终端会丢弃选择——所以那样高的频率让
Ctrl+O / Ctrl+D 在回合结束前根本无法选中复制文本。`Unchanged` 在触碰 sink 之前短路。
没有可比的帧时（刚清屏、resize 后、写入失败后）退回 `Full` 绘制，空行因此被清掉。

diff 来自 `Buffer::diff`，`visible_cells` 的宽字形与 VS16 处理也取自那里，所以部分重绘不会
撕裂完整绘制能正确处理的表格。

## 离开的原子性

`exit_overlay` 的离开等待返回重绘：下一次 `draw` / `reflow` 在同步更新**内部**发出
`LeaveAlternateScreen`，于是切回与内联补绘构成一个呈现状态，而不是先闪出一个过时的主屏幕
（`overlay_pending_leave`）。主屏幕仍持有 overlay 离开时的内联会话——overlay 延迟提交且从不
移动 viewport——所以返回不需要重新上传图片（`docs/ui/images.md`）。

## 测试对应

`src/term/tests.rs` 的 `overlay_paint` 测试；`scripts/smoke/phases/158-overlaysync.sh`。
