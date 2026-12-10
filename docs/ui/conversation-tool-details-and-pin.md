# 会话的展开单元格与固定提示条

这一页被 `conversation.rs`、`view.rs`、`theme`、`src/tui/actions/mouse.rs`、
`src/tui/view.rs` 与 `scripts/smoke/phases/156-fullscreen.sh` 引用
（`docs/ui/conversation-tool-details-and-pin.md`）：两件事——展开一个工具单元格时窗口锚点
怎么放，以及问题滚出视野后顶部那条**固定提示**怎么工作。

## 固定提示条（pin）

当整条消息都滚出窗口时，窗口顶部所在的那个回合会被固定在一个保留行上，让**问题和它的
答案保持在一起**（`src/tui/view.rs` 的 `pinned_row`）。固定条带**属于会话**：它跨越
**行宽而不是屏幕宽**——侧栏和滚动条都在它之外（`full_text_width` 扣掉
`SCROLLBAR_COLUMNS`）。

它是一个**摘要**，不是原文：比窗口更宽的问题在条里折行并标 `…`，而消息自己的首行是普通
折行——冒烟用这个形状区分两者（`156-fullscreen.sh` 用一张宽表当载具，因为它的回复足够高，
能把问题顶出去）。**点击那条固定行**会滚动回去，把提示带回视野
（`on_pin_row` → `scroll_to_pinned_prompt`，`src/tui/actions/mouse.rs`）。

## 已结束工具的折叠

回合进行中，历史里已经结束的调用只留一行（`docs/ui/tool-streaming.md`
*回合进行中：结束即收*）；点击这一行把它展开成完整正文，锚点规则与下面相同。
展开的 C11 回看也保留完整正文，不受“结束即收”影响。

## 展开单元格的锚点

点击展开/折叠后，窗口顶部的位置由纯函数 `expanded_anchor_top` 决定：该项的第一行被放回它
原先占据的屏幕行（`item_start - screen_row`），然后钳制到尾部最后一页，并且——这是高单元格
需要的一部分——**钳制到 `item_start` 本身**，于是窗口绝不会从被点击项**下方**开始、在打开
它的那次点击后把它自己的头部滚出顶部（`src/tui/view.rs`，测试
`an_expanded_cell_never_pushes_its_own_header_off_the_top`）。

`None` 表示"跟随尾部"（该项已在底部页可见，或整个尾部都放得下）。因为是纯函数，三种情况
无需终端即可单测。

## 测试对应

- `src/tui/view/tests.rs` 的 `an_expanded_cell_never_pushes_its_own_header_off_the_top`；
- `crates/zeroth-ui/src/ui/tests/pinned_prompt.rs`；
- `scripts/smoke/phases/156-fullscreen.sh`。
