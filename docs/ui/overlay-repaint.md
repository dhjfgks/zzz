# Overlay 重绘：diff 基线、静默帧与页面切换

这一页记 alternate screen 上帧与 overlay 的重绘规则，被 `term.rs`、`src/tui/view.rs`、
`docs/research/tui-rendering.md`、`docs/slash-commands/diff.md` 引用。

## 一张基线

`overlay_prev` 是整个屏幕上次画出的帧，也是对话帧与 overlay 帧共同的 diff 基线。
每一帧只在几何相同（同尺寸）时与它比较，只发变化的单元格；一次单字符编辑通常
只传几个单元格。resize、进入/退出 overlay、写入失败都会丢弃它——这些操作让屏幕
处于旧基线不再描述的状态。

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

## 页面切换的原子性

overlay 只是同一屏幕上的另一帧：`enter_overlay` / `exit_overlay` 丢弃旧的 diff 基线，
由下一次绘制整屏重画。对话与 overlay 共用 `overlay_prev`，因此从 Ctrl+O / Ctrl+D /
`/resume` 返回时不会先闪出一个过时的页面，也不会重传图片——整个会话期间屏幕缓冲
和图片传输都没有变（`docs/ui/images.md`）。

## 测试对应

`src/term/tests.rs` 的 `overlay_paint` 测试；`scripts/smoke/phases/158-overlaysync.sh`。
