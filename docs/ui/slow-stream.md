# 慢流：静止帧的静默与重绘的边界

这一页记慢速模型下的帧行为，被 `term.rs`、`stream_render.rs`、`layout.rs`、dummy 后端与
`docs/agents/agent-view-streaming.md` 引用。不闪的总原则在 `docs/ui/flicker.md`。

## 静止即静默

`inline_seat` 记录上一帧留下的光标 `(x, y, visible)`。未变化的帧若位置也没变，**完全不发出
任何内容**——没有同步更新括号、没有 `Hide`、没有光标移动。没有它，动画链的 32 ms tick 会
永远重绘未变化的 live region，带 `cursor_trail`（kitty）的终端会把重复定位表现成闪烁，即使
一个单元格都没动。

## 帧清空哪一行

`painted_bottom` 是"live region 正下方那一行"，以最后一次**绘制**时的状态为准——与
`region.height` 不同，它不受两次绘制之间 `set_view_height` 重新同步的影响。它随每次
`scroll_up` 一起移动（已绘制的行随屏幕移动）。`render_frame` 用它精确清空**上一个区域遗留
在刚绘制区域下方**的行——这是帧唯一会做的清空，因为提交现在是原地重绘，不再先清区域
（`docs/ui/flicker.md`）。循环也读它来区分贴底固定的 modal 与仍悬浮的 modal
（`docs/state/permissions.md`）。

## 光标的显示与隐藏

不该显示光标的帧（`ui::cursor_visible`——权限提示的选项列表是菜单，不是输入框）跳过
`Show`，帧开头的 `Hide` 保持生效。

## 慢速 pty 的边界

提交帧只有几 KB，一次 pty 读取是 4 KB——不支持 mode 2026 的终端会渲染半解析帧。这正是一切
"覆盖而非先清"规则的动机（`docs/ui/flicker.md`）。dummy 后端的节奏由
`ZEROTH_CHUNK_DELAY_MS` 控制，用来在冒烟里模拟慢流（`docs/agents/agent-view-streaming.md`）。

## 测试对应

`crates/zeroth-ui/src/ui/tests/stream_render.rs`、`tests/stream_stress.rs`、
`tests/mod.rs`；`scripts/smoke/phases/015-sync.sh`。
