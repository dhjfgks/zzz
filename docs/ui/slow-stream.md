# 慢流：静止帧的静默与重绘的边界

这一页记慢速模型下的帧行为，被 `term.rs`、`stream_render.rs`、`layout.rs`、dummy 后端与
`docs/agents/agent-view-streaming.md` 引用。不闪的总原则在 `docs/ui/flicker.md`。

## 静止即静默

`screen_seat` 记录上一帧留下的光标 `(x, y, visible)`。未变化的帧若位置也没变，**完全不发出
任何内容**——没有同步更新括号、没有 `Hide`、没有光标移动。没有它，动画链的 32 ms tick 会
永远重绘未变化的实时区域，带 `cursor_trail`（kitty）的终端会把重复定位表现成闪烁，即使
一个单元格都没动。

## 帧的边界

整帧拥有整个 alternate screen：每帧把屏幕的每个单元格都合成出来，与上一帧 diff。
没有"区域下方遗留的旧行"需要单独追踪——不存在的行就是空白单元格，差分自然会把
它们清掉。`resize` 会丢弃 diff 基线并强制整屏重绘，因为模拟器在其下方重新排布了
缓冲区；否则腾出的行会保持过时。几何相同的重报则完全静默（`docs/ui/full-screen.md`）。

## 光标的显示与隐藏

不该显示光标的帧（`ui::cursor_visible`——权限提示的选项列表是菜单，不是输入框）跳过
`Show`，帧开头的 `Hide` 保持生效。

## 慢速 pty 的边界

一帧可能有几 KB 到几 MB；一次 pty 读取是 4 KB——不支持 mode 2026 的终端会渲染半解析帧。
整帧仍包在一个同步更新里，且只在必要时整屏重绘，因此这种终端最多看到一个部分更新的
页面，而不是逐行闪烁（`docs/ui/flicker.md`）。dummy 后端的节奏由
`ZEROTH_CHUNK_DELAY_MS` 控制，用来在冒烟里模拟慢流（`docs/agents/agent-view-streaming.md`）。

## 测试对应

`crates/zeroth-ui/src/ui/tests/stream_render.rs`、`tests/stream_stress.rs`、
`tests/mod.rs`；`scripts/smoke/phases/015-sync.sh`。
