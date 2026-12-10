# `?` 快捷键带与输入框周围的条带

`crates/zeroth-ui/src/ui/menu.rs`、`layout.rs`、`tests/menu.rs` 与两个 smoke 相位引用这一页
（`docs/ui/shortcuts.md`）：输入框下方的条带族——`/` 命令面板、`@` 文件选择器、`?` 快捷键浮层。

## `?` 的三条规则

1. **空输入框**按 `?` 打开快捷键带，覆盖在输入框之上；
2. 再按一次 `?` 收起；
3. 输入框**已有文字**时，`?` 只是一个普通字符。

`scripts/smoke/phases/011-shortcuts.sh` 逐条钉住，并在不同终端宽度下各开一个会话验证
带的自适应排布。

## 几何：宽度决定列数，行数取实际

`shortcuts_lines` 不给定高度、不裁剪：终端宽度容得下多少列就排多少列，因此行数尽可能少。
`shortcuts_rows` 取整条带的**实际行数**；`live_height` 经条带参数算进去，`render_live` 在终端
容得下的地方精确绘制这么多行（与 `menu_rows` 天然一致），终端太矮时只画拿到的行、最后一行
交代没放下的内容（`crates/zeroth-ui/src/ui/menu.rs`）。

窄到 53 列以下时，第一项会丢掉 `for` / `to` 省两列——这正好留出 strip 的几行来预览
（`scripts/smoke/phases/099-bandpreview.sh`）。

## 不换掉的东西

带打开时，框体仍有两条横线、回合状态行（`Working…`）仍在——两者都不能为了放带而被交易掉
（`099-bandpreview.sh`）。

## 测试对应

`crates/zeroth-ui/src/ui/tests/menu.rs`、`tests/views.rs`；
`scripts/smoke/phases/011-shortcuts.sh`、`099-bandpreview.sh`。
