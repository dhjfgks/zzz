# 会话栏：全屏模式的工作区条

`crates/zeroth-app/src/app/keys.rs`、`mod.rs` 与 theme 引用这一页（`docs/ui/workspace.md`）：
拥有屏幕的**全屏模式**底部那条会话栏（session bar）。

## 形状与按键

- `SESSION_TAB_WIDTH = 28`，`SESSION_BAR_ROWS = 1`（`crates/zeroth-ui/src/ui/theme/chrome.rs`）；
- 没有 agent 标签时，栏里只有一个条目：`● main · N shells`，那个计数是唯一能操作的东西——
  ↓ 点亮它；
- 会话栏**只认自己的键**，其余情况自我清除并把键透传下去；它排在 ↓ 管理器**之上**（所以
  搜索可以盖在栏上），也排在 Ctrl+C 之上（所以一次按键能取消那个搜索）
  （`crates/zeroth-app/src/app/keys.rs`）。

## 与 footer walk 的关系

footer walk **先走进会话栏**（全屏模式），内联 footer 只在没有栏的地方使用
（`crates/zeroth-app/src/app/keys.rs` 的 `walk_footer`）。

`set_fullscreen(on)` 由边界在启动时设一次：这个模式下 PgUp/PgDn/Ctrl+Home/Ctrl+End 滚
**transcript** 而不是 composer，空输入框上的 ↓ 可能踩上会话栏；内联 viewport 两者都不做
（`crates/zeroth-app/src/app/mod.rs`，`docs/ui/full-screen.md`）。

**注意：**程序只有全屏一种界面（AGENTS.md §0.2）——`set_fullscreen` 是启动一次的设置，不是
运行期切换出第二套布局；`-p` 是无屏，不是第二种界面。

## 测试对应

`crates/zeroth-app/src/app/tests/views.rs`、`crates/zeroth-ui/src/ui/tests/` 的 footer 测试。
