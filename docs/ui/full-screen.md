# 全屏界面：唯一的交互屏幕

`zeroth` 的交互界面只有一种：应用独占终端的 alternate screen，每一帧从
`App`/历史**合成**整屏，再与上一帧做差分绘制。会话不写入终端的 scrollback；
滚动、回看和长输出都由应用自己的窗口承担。`-p` 是无屏运行，不是第二种界面。
实现在 `src/term.rs`（`Screen`）与 `src/tui/view.rs`（帧的合成）。

之前的 inline viewport、`--inline`/`--fullscreen` 开关、`ZEROTH_TUI` 选择器与
scrollback 提交管道已删除；遇到遗留引用按本页的全屏模型处理。

## 一帧是什么

`Screen::draw_full_with_tail` 接收三样东西：

- **会话尾部**：`src/tui/view.rs` 从 `App` 历史、进行中的回复、流式区域与
  framed view 的流动行拼出的、当前窗口可见的 `Line`；
- **实时区域高度**：底部 composer / 条带 / footer 的行数（至少让一行给
  会话窗口，否则矮终端上 `esc to interrupt` 会被整屏吃掉）；
- **滚动条单元格**：会话窗口在整体尾部中的位置。

底部实时区域由 `ui::render_workspace_live_cached` 画；顶部会话窗口只是尾部
的一段切片。两者合成到同一个 buffer，图片在同一帧内打戳记，光标只落在
`ui::cursor_position` 给出的最终位置。整帧包在同步更新（BSU/ESU）里，因此
滚动、差分和光标移动不会露出半帧。

## 屏幕归应用所有

- **没有 scrollback 提交。** 事件先进入 `App` 历史与流式缓冲，绘制 tick 再把
  它们合成到帧里；overlay 打开期间也一样，返回时只是重画同一份历史。
- **滚动是应用状态。** Ctrl+Home/Ctrl+End/PageUp/PageDown 移动窗口
  （`full_top`）；不在底部时出现 `↓ N new`，回到底部即清除。
- **窗口首行会钉住。** 提问滚出屏幕时，它被钉在窗口顶部作为摘要行，答复从
  下一行开始，问与答不会分处两个屏幕（`docs/ui/conversation-tool-details-and-pin.md`）。
- **overlay 是同一屏幕上的页面切换。** Ctrl+O / Ctrl+D / `/resume` /
  `/hooks` 只是替换帧内容，不进入第二个终端缓冲区；关闭后下一帧照常从
  `App` 重画。
- **退出恢复原样。** `Screen::restore` 离开 alternate screen、关闭鼠标捕获、
  弹出键盘增强与 bracketed paste、关闭 raw mode；panic hook 走同一条路径，
  崩溃不会把 shell 留在黑屏或 raw mode 里。

## 阅读位置：锚在答复的首字

视口停在哪儿由**内容位置**决定，不由行号——中间插进工具卡、旁白或折叠
摘要时行号会变，内容位置不会。规则（`src/tui/view.rs` 的
`update_turn_top_anchor`）：

- **只看答复**。一个用了十个工具的回合，回合开头是用户提问，答复在十张工具卡
  下面；把回合开头留在屏顶等于让人先读一遍过程。所以自动锚定落在**本回合答复的
  首行**：正在流式时是流式段起点，答复已落地时是那条助手消息。工具段在它上面
  收成一行（`docs/ui/redesign.md` §1.3.4）。
- **答复超过一屏才锚**。答复短到一个屏幕放得下时，起点落到底部钳位之下，视图
  直接回到底部（跟随尾部）——不在上方留白，也不把短答复顶到屏幕最上面。
- **过程一开始就让位**。答复之后又开始调工具、思考或出旁白时，锚点立刻释放、
  视图回到跟随尾部——否则从别的标签页切回来的人会看到停在原处的旧画面，新调用
  全在视口下方。同一回合里**下一段**长答复仍会重新从首字锚起。
- **用户动手即释放**。一旦滚动（视口不再是跟随状态），本回合余下时间不再自动
  锚定；新回合开始才重新允许。被用户滚走后，同一回合不会再把视图拽回答复顶部。
- 当前回合的**提问行**会被钉在滚动区上方（`docs/ui/conversation-tool-details-and-pin.md`），
  所以答复首字是滚动区的第一行——提问与答复各自待在自己的位置。

## 共同的保证

1. **一帧是原子的**：同步更新括号之内，绝无中间态。
2. **光标只在最终位置显示**：每帧主题期间隐藏，定位后再 Show；不显示光标的帧
   （权限提示、菜单）跳过 Show。这样 resize/`/clear` 归位时不会拖出 cursor-trail。
3. **overlay 覆盖期间的事件不会丢**：它们照常进入 `App` 历史与流式缓冲，
   overlay 关闭后的第一帧从历史重画，不丢也不重。
4. **启动失败终端原样**：raw mode 精确恢复，连 macOS 的 `PENDIN` 位都清了
   （`stty -g` 前后一致）。
5. **图片只在固定表面绘制**：滚动帧不预留图片格子，整帧重绘会在图片下方滚动，
   留下鬼影（`docs/ui/images.md`）。

## resize：相同几何是空操作，宽度变化才作废换行

`resized` 对**相同几何**是空操作：终端会因为与布局无关的原因重报当前尺寸（切回一个
标签页、窗口重新显示、tmux 重新附着），把它当成 resize 会作废 diff 基线，于是每次
切回来都整屏重绘——看起来就是屏幕一跳。

真实变化里，高度只改变窗口切片；**宽度**会改变换行，因此作废行缓存，下一次
绘制从历史重排（`full_tail_dirty`）。帧缓存、滚动锚点和命中图都从 `App` 加
宽度派生，没有第二份真值。

## 冒烟套件跑在全屏上

alternate screen 没有终端 scrollback，但相位仍要断言已经滚出当前屏的内容。套件
因此改读**应用自己的滚动窗口**：`scripts/smoke/lib.sh` 的 `pane()` 见到 `-S` 就调用
`full_history`——先 C-End 到尾部，再 PageUp 逐页 capture（只取最近的、最多 24 页），
最后 C-End 回尾跟随，并把相邻页的重叠行去掉（钉住的提问摘要、状态行先剥掉）。
流式回合中检测到运行中的状态行就只返回当前屏，避免翻页和尾部锚定打架。`CFG_ENV` 不再设 `ZEROTH_TUI=inline`；`SMOKE_CAPTURE_FULL=0` 可临时
退回 tmux 直接 capture 做对照。

## 测试对应

- 边界行为（帧原子性、光标、恢复、overlay 页面切换、宽度重排）：`scripts/smoke.sh`
  与 `scripts/smoke/phases/` 的对应相位，以及 `tests/` 下的集成测试；`src/term.rs`
  是 I/O 边界，按项目约定由 smoke 验证。
- 几何与 headless：`src/term/tests.rs` 的 `Screen::headless` 与 `resized` 测试。
- 全屏 UI：`scripts/smoke/phases/156-fullscreen.sh`。
