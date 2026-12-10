# `/export` 页面：UI 侧的形状

这是 `docs/export.md` 的 UI 侧页面，被 action、registry、keys、`export_view.rs`、
`src/tui/export.rs` 引用。功能说明（两个目标与边界行为）在根页；这里记**渲染与边界细节**。

## 页面形状

`/export` 是只读的两行页面（Copy to clipboard / Save to file），presentation 沿用
`/donate` 页：家族横线、两列内嵌、高亮行的 `❯` 标记、暗色提示。两个目标列在列表里，
即将被选中的那个把描述显示在下方（`/settings` 风格）——所以每一行都易读，且每个目标的
效果恰好解释一次（`crates/zeroth-ui/src/ui/export_view.rs`）。

`export_view_lines` 逐行构造带框正文，高度从 `export_picker_height` 取实际行数，因此
`live_height` 与 `render_live` 天然一致。它和 `/donate` 一样**没有文本字段**，打开期间
上方运行中的单元格保持无按键提示（`src/tui/actions.rs`）。打开/关闭都不需要回收内容
（那些行是常量），关闭后区域折叠回 composer。

## 边界：内容由纯层定，落地在这里

纯层已经定好内容——屏幕上的 transcript 经 `ui::export_text` 折到终端宽度——以及目标
（`Action::Export(ExportTarget)`）。边界 `src/tui/export.rs` 把 transcript 送到目标：剪贴板
（走 `/copy` 的同一模块，对应 `/donate` 的 `copy_donation_address`）或会话旁边的一个文件。

## 测试对应

`crates/zeroth-ui/src/ui/tests/export_view.rs`、`crates/zeroth-app/src/app/tests/export.rs`、
`scripts/smoke/phases/122-export.sh`。
