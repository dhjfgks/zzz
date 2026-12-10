# 核心与宿主的拆分：`Session` 的三个阶段

这一页记 `src/tui/` 里 `Session` 结构拆分的三个阶段（Phase 1/2/3），被
`conversation.rs`、`screen.rs`、`view.rs`、`mod.rs` 的模块文档引用。目标是让
**纯核心**（`App`）和**宿主边界**（终端、时钟、通道、文件）之间的缝清晰到能单测。

## Phase 1：视图从 `Session` 里独立出来

`ConversationView` 拥有"屏幕模式从 `App` 加尺寸推导出的一切"——帧缓存、滚动锚点、
命中图、指针状态、展开集合——集中在一个值里，因此 `Session` 不再是视图的所有者
（`src/tui/view.rs`）。每个字段都能从 `App` + 终端尺寸重建，**没有一个是产品所需
内容的唯一副本**：这就是第二个会话以后能拥有自己视图的原因，也是测试
`a_fresh_view_rebuilds_the_same_frame` 固定的内容。删掉 surface 缓存的规则见
`docs/research/tui-rendering.md`。

## Phase 2：一个 screen 缝

`Screen` 是"会话唯一的屏幕"：它持有 viewport，并命名当前用的那套契约
（`src/tui/screen.rs`）。从前 `Session` 直接点名 `InlineViewport`、在每个调用点问
`fullscreen()`；现在调用方只请求"画一个区域"或"画一帧"，由 screen 决定对应
viewport 的哪个入口。commits、光标查询、覆盖层这些方法仍归 viewport。
注意：程序实际只有全屏一种界面（AGENTS.md §0.2），这条缝是把模式收敛到一个
命名点，不是开第二种布局。

## Phase 3：会话运行时独立

`Conversation` 是 `App` 周围的**边界那一半**：谁在回复（`ModelSession`）、一个回合/
子代理/后台 shell/每个 worker 的通道、注册表与存储、时钟、在飞回合的句柄、工作目录
（`src/tui/conversation.rs`）。`App` 仍是会话的纯模型。屏幕和视图与它并列。

## `Session` 的形状

```rust
pub(crate) struct Session<'t> {
    screen: Screen<'t>,        // Phase 2
    view: ConversationView,    // Phase 1
    conversation: Conversation, // Phase 3
    // ...
}
```

`'t` 来自 viewport 的借用：`main.rs` 保留所有权，所以即使事件循环返回错误也能
恢复终端。字段私有，各功能区通过自己的 `impl Session` 块直接访问。

## 测试对应

`src/tui/view/tests.rs` 的 `a_fresh_view_rebuilds_the_same_frame` 与 screen 的分派测试；
`src/main.rs` 的终端恢复路径由 smoke 覆盖。
