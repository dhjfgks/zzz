# 会话栏：全屏模式的工作区条

`crates/zeroth-app/src/app/keys.rs`、`mod.rs` 与 theme 引用这一页（`docs/ui/workspace.md`）：
拥有屏幕的**全屏模式**底部那条会话栏（session bar）。

## 多代理工作台

有代理时，按 ↓ 聚焦会话栏，标签上方展开最多五行，按 ← / → 跟随当前选择滚动。
每行显示状态、任务；宽屏补充代理类型、最近活动、耗时、工具次数和 token。
单击工作台行或按 Enter 切换代理，Esc 或 ↑ 收起。最底行仍是原有标签，
不会因面板展开改变点击位置。只在聚焦时占用额外行数。

## 形状与按键

- `SESSION_TAB_WIDTH = 28`，`SESSION_BAR_ROWS = 1`（`crates/zeroth-ui/src/ui/theme/chrome.rs`）；
- 没有 agent 标签时，栏里只有一个条目：`● main · N shells`，那个计数是唯一能操作的东西——
  ↓ 点亮它；
- 有标签时 ↓ 聚焦栏，`←/→` 换标签，`Enter` 进入/离开对应的会话视图，`x` 停掉聚焦
  标签上的 agent（`● main` 上什么也不停），`Esc`/`↑` 把按键交回 composer；
- 会话栏**只认自己的键**，其余情况自我清除并把键透传下去；它排在 ↓ 管理器**之上**（所以
  搜索可以盖在栏上），也排在 Ctrl+C 之上（所以一次按键能取消那个搜索）
  （`crates/zeroth-app/src/app/keys.rs`）。

## 与 footer walk 的关系

footer walk **先走进会话栏**（`crates/zeroth-app/src/app/keys.rs` 的
`walk_footer`）。PgUp/PgDn/Ctrl+Home/Ctrl+End 滚的是 **transcript** 而不是
composer，空输入框上的 ↓ 会踩上会话栏；`-p` 无屏，没有按键可走
（`docs/ui/full-screen.md`）。

程序只有全屏一种界面（AGENTS.md §0.2）；这里没有运行期切换出第二套布局的开关。

## 测试对应

`crates/zeroth-app/src/app/tests/views.rs`、`crates/zeroth-ui/src/ui/tests/` 的 footer 测试。
