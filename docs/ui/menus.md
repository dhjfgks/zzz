# `App.menus`：临时接管输入框的菜单

`crates/zeroth-app/src/app/mod.rs` 的字段注释引用这一页（`docs/ui/menus.md`）：
`pub menus: Menus` 持有那些**临时接管输入框**的菜单。

## 与 overlays 的区别

- **`menus`**：替换 composer 的轻量菜单——`/settings`、`/model`、`/skills`、`/hooks`、
  `/mascot`、`/spinner`、`/theme`、`/donate`、`/export`、`/secrets`、`/context`、`/usage`
  等。它们打开时，输入框那块区域被菜单占用；Esc/Ctrl+C 关闭后区域在下一次绘制时
  折叠回 composer。它们**没有文本字段**，所以按键不被它们吞掉时下方一直可见的运行中
  单元格保持无提示（`crates/zeroth-app/src/app/status.rs`）。
- **`overlays`**：剩下的全屏 surface——各种 pager、onboarding、agent 视图、工具输出
  （Ctrl+O）、上下文（Ctrl+D）。

## 菜单打开时的按键

`/hooks`、启动评审等**无文本选择器**与 ↓ 管理器带都被当作"菜单"处理：光标不保留
（`crates/zeroth-ui/src/ui/layout.rs` 的 `menu_only`）。例外：`/mcp` 的 Auth 页有
`URL >` 字段，那种菜单保留光标（`docs/tools/mcp.md` 的残留称呼）。

↑/↓ 在菜单两端**绕回**（第一行 ↑ 到末行），这是所有菜单统一的语法
（`docs/tools/hooks-menu.md`）。

## 测试对应

`crates/zeroth-app/src/app/tests/views.rs`；`crates/zeroth-ui/src/ui/tests/menu.rs`。
