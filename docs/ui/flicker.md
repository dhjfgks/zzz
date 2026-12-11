# 不闪：帧的原子提交与差分重绘

这一页记整帧为什么不闪，被 `term.rs`、`view.rs` 与
`docs/research/tui-rendering.md` 引用。渲染的分层见那页；这里只讲**提交顺序**。

## 一次同步更新里落地

`Screen::draw_full_with_tail` 把对话窗口、实时区域和光标放进**同一个同步更新**
（BSU/ESU）：帧先在缓冲区里完整合成，再整块发给终端。所以绝不会出现"对话框
已更新、实时区域还是旧的"这种可呈现的中间态——那就是闪烁（`src/term.rs`）。
`resize`、`/clear`、历史回退只作废帧缓存，下一帧仍走同一条整帧路径；没有
scrollback 提交队列，也没有"先提交尾巴再补盒子"的两段写。

## 差分，绝不先清屏

静止或小改动的帧只发送**与上一帧不同的单元格**：一次按键通常只传几个单元格。
过去每帧先用 `ESC[J` 清空再重绘，不支持 mode 2026、渲染半解析帧的终端会看到
内容消失又出现；现在只有几何变化（resize、页面切换）才整屏重绘，且仍在一个
同步更新内完成。

## 光标全程隐藏

硬件光标在每帧整个主体期间隐藏，只在最终提示位置重新显示（`Hide` 在同步更新开头，
`Show` 在定位之后）。这样 resize、滚动与整帧重绘把它移动时，kitty 的
cursor-trail 不会拖出长痕。不该显示光标的帧（比如权限提示的选项列表是菜单，
不是输入框）直接跳过 `Show`，隐藏持续生效（`docs/state/permissions.md`）。

## 静止即静默

未变化的帧若光标位置也没变，**完全不发出任何内容**——没有同步更新、没有 `Hide`、
没有光标移动。否则 32 ms 的动画 tick 会永远重绘静止的实时区域，带 cursor-trail
的终端会把重复定位表现成闪烁（`docs/ui/slow-stream.md`）。

## 测试对应

`src/term/tests.rs`、`crates/zeroth-ui/src/ui/tests/stream_render.rs`、
`tests/stream_stress.rs`；`scripts/smoke/phases/015-sync.sh`、`158-overlaysync.sh`。
