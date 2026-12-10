# 不闪：帧的原子提交与覆盖式重绘

这一页记 live region 为什么不闪，被 `term.rs`、`stream_render.rs`、`view.rs` 与
`docs/research/tui-rendering.md` 引用。渲染的分层见那页；这里只讲**提交顺序**。

## 一次同步更新里落地

`InlineViewport::draw` 把两件事放进**同一个同步更新**：把 `insert_before` 排队的已完成行
写到 viewport 上方（scrollback 增长），以及重绘 live region 盒体。所以绝不会出现"已刷新的
状态缺少盒子"——那就是流式闪烁（`src/term.rs`）。排队的行在 overlay 覆盖期间**等待**，
overlay 返回时通过一次普通 `draw` 整体刷新（不变量 4）；而 `reflow`（resize / `/clear` /
回退）会**丢弃**队列，因为清除重建会从历史重新生成那些内容。

## 盒子原地覆盖，绝不先清

`render_frame` 按 `repin` 滚动后，把单元格**覆盖到目标行当前持有的内容之上**，不清空它们。
过去提交前会 `ESC[J` 清空整个区域，于是每个提交帧里都有一个可呈现的"无盒状态"；同步更新
下不可见，但不支持 mode 2026、渲染半解析帧的终端会每提交一行就看到盒子消失又出现——
慢速模型下每秒闪一次。改成覆盖后，那种终端最坏只看到一个部分更新的盒子。

**帧确实清空的**只有：上一个已绘制区域占据、位于新区域**下方**的行（`repin.clear_below`
的收缩腾出行，或 `painted_bottom` 随滚动携带的尾部）。盒子是最底部的内容，清空它下方
绝不会闪。

## 光标全程隐藏

硬件光标在每帧整个主体期间隐藏，只在最终提示位置重新显示（`Hide` 在同步更新开头，
`Show` 在定位之后）。这样 reflow 归位、scrollback 提交把它猛拉再拉回时，kitty 的
cursor-trail 不会拖出长痕。不该显示光标的帧（比如权限提示的选项列表是菜单，不是输入框）
直接跳过 `Show`，隐藏持续生效（`docs/state/permissions.md`）。

## 静止即静默

未变化的帧若光标位置也没变，**完全不发出任何内容**——没有同步更新、没有 `Hide`、没有
光标移动。否则 32 ms 的动画 tick 会永远重绘静止的 live region，带 cursor-trail 的终端会
把重复定位表现成闪烁（`docs/ui/slow-stream.md`）。

## 测试对应

`src/term/tests.rs`、`crates/zeroth-ui/src/ui/tests/stream_render.rs`、
`tests/stream_stress.rs`；`scripts/smoke/phases/015-sync.sh`、`158-overlaysync.sh`。
