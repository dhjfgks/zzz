# `/diff`：全屏 Git diff 复核视图

`/diff` 打开一个全屏视图，复核工作树与索引的改动。渲染是**纯函数**
（`crates/zeroth-ui/src/ui/diff_view.rs` 的 `render_diff_view`）：不读 Git、不碰终端，
只接收 `App` 里已经备好的 `diff_review()` 数据与屏幕区域。Git 的读取在边界层完成。

## 布局分区（按 `app.diff_review()` 的状态）

1. 先定页头与页脚；
2. 中间按状态选文案，或左右分栏显示 diff；
3. 窄于 `DIFF_SPLIT_MIN_WIDTH` 时只显示当前焦点所在的那一栏。

## 测试对应

- `crates/zeroth-ui/src/ui/diff_view.rs` 的布局测试；
- `scripts/smoke/phases/120-diff.sh`、`122-export.sh`；
- 相关 overlay 重绘规则见 `docs/ui/overlay-repaint.md`。
