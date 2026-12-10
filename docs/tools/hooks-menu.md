# `/hooks`：hooks 浏览与信任切换

`/hooks` 打开一个只读浏览菜单，列出所有配置过的 hook——用户的文件和项目的文件，
每条带它的信任状态，详情页可以逐条切换信任。纯命令返回意图，边界（`src/tui/settings.rs`）
派生数据。信任的判定来自启动评审与 `trust.json`（`docs/state/config-review.md`、
`docs/state/project-config.md`），这里只浏览和改变它。

## 布局：内容驱动的高度

沿用 ↓ 管理带的模式，而不是 `/settings` 的固定槽位：`hooks_view_lines` 逐行构造
整个带框正文——事件说明可能多行，详情页的命令框会折行——所以高度自然就是
`lines.len()`，`hooks_menu_height` 与 `render_hooks_menu` 不可能对不上
（`crates/zeroth-ui/src/ui/hooks_view.rs` 的模块文档）。

主列表是带框的事件列表：标题、`{N} hooks configured`、一条 ℹ banner、按事件分组
的计数与摘要，对齐排布。渲染成**内联**菜单时取代输入区、底部锚定；比区域高的
详情页把提示与关闭横线留在屏上，被跳过的顶部流进回滚缓冲
（`docs/ui/view-flow.md`）。

## ↑ 选择会绕回

选择器的 ↑/↓ 在两端**绕回**（第一行按 ↑ 到末行，末行按 ↓ 到第一行），这是现在所有
菜单的语法。`/settings`、`/hooks`、`/skills` 都曾因固定步数 walk 而被新增命令打破，
绕回取代了那个旧写法（`scripts/smoke/phases/001-first-turn.sh`）。

## 测试对应

- `crates/zeroth-ui/src/ui/tests/hooks_view.rs`、`crates/zeroth-app/src/app/tests/hooks_menu.rs`；
- `scripts/smoke/phases/075-hooksmenu.sh`（植入一个在启动评审时已授信的 hooks.json，
  验证 palette 入口 → 事件列表 → 详情页）。
