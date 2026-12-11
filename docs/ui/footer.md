# 页脚与输入框上方的待办行

页脚占实时区域最底**两行**，平时显示会话本身：位置在上，上下文与模型在下。

```text
  ~/Codes/zeroth-remake (main*)
  9.7%/272k (auto) 2 shells                                          ✻ deepseek-v4.1-flash medium
```

实现：`crates/zeroth-ui/src/ui/footer.rs`。同一个两行位置也会被搜索行、shell 提示、
回溯提示与 agent 选择占用——它们出现时整个页脚让位（各占 1 行）。

## 为什么是两行

单行放不下“位置 + 这一趟的上下文 + 模型”三件事。挤在一行里的结果是每一段都被
压成缩写，而缩写之间又互相干扰：路径吃掉了模型的预算，模型吃掉了占比的预算。
拆成两行后，每一行各自有一个主题，压缩时只会牺牲自己那一段。

两行是**恒定**的高度，不是按需出现的——`footer_height` 在有会话时永远返回 2，
所以一条 shell 启动、一次上下文变化都不会改变页面布局。

## 第一行：位置

`  {cwd} ({branch}{dirty})`。

- **cwd**：多级路径默认折叠成 `…/{末级目录}`；太窄再压缩成从右往左的保留片段。
  颜色是页脚的暗色——路径不是成功状态。
- **分支**：` (main*)`，`*` 表示有未提交改动；没有分支时整段省略。

## 第二行：上下文与模型

左边是这一趟的上下文占用与后台 shell，右边靠右是模型链，两者之间用空格填满。

左侧顺序：

1. `{占比}%/{窗口}`：当前上下文占窗口的比例，一位小数 + 量级缩写，例如
   `9.7%/272k`。自动压缩开着时后面跟 ` (auto)`。窗口未知时整段省略。
   颜色随填充变暖（75% 琥珀 → 90% 红）。
2. `{N} shell(s)`：后台命令计数。`Ctrl+B` 聚焦时这段反色。

**启动以来的 token 与缓存账目**（`↑ ↓ R W CH%`、请求数）不在页脚：它们是按需
信息，归 `/usage` 页（`docs/ui/usage.md`）。常驻行只留决定“现在要不要动手”的
那几段；`Ctrl+O` 的回合摘要 `Ran N tools · … · +N −M` 负责单轮代价。

右侧：`✻ {model} [{thinking}] [{speed}]`。

- `✻` 是唯一的模型标记，不因 provider 而变。模型名用页脚最亮的中性墨色，
  不再是活动强调色（accent 只给正在发生的事）。模型 id 带 provider 前缀时只显示最后
  一段（`commandcode/deepseek/deepseek-v4.1-flash` → `deepseek-v4.1-flash`）。
- 可推理的模型在名字右边带思考模式（Ctrl+T 轮换），`fast` 速度档同理
  （标准档不写）。两者用同一个“限定词”颜色，读作同一个事实。

## 权限模式

贴右缘：`manual` / `edit` / `auto` / `master`，颜色随“不问就允许什么”变暖。它有
自己的区域（不是空格分隔的段），所以左侧被截断时**永远不牺牲**这一格——安全含义
不能被省略号吃掉。权限被禁用（`ZEROTH_PERMISSIONS=0`）时整格不显示。

## 截断规则

- 左段按**整段**丢弃：装不下的那一段整段不画，不截半个数字。
- 右段（模型链）自己超宽时先被截断补 `…`，因为模型名不该把行尾顶出屏幕。
- 第一行超宽时从右截断补 `…`。

## 草图页脚的变体

- 会话信息尚未注入（启动第一帧）：两行都为空，不留空白行。
- 图形终端左侧有一个页脚徽标：两行都从徽标右侧开始（`footer_lines_leading`），
  宽度预算仍是整行——徽标只移动起点，不挤压内容。
- 子代理会话视图：显示**那个**代理的模型与它自己的上下文占比（`docs/agents/
  agent-context-gauge.md`）；若它的类型钉了另一个模型，就显示那个模型且不带思考标记。
- 草稿可转向时（有内容、非 shell、无附件）：第二行换成 `Enter steers · Tab queues`
  提示。

## 输入框上方的待办行

排队消息与**尚未交付的转向消息**画在输入框顶边之上（`docs/input/queue.md`），样式
与用户消息一致（`❯ …`）。它们占的行数由 `queued_rows` 精确报告，`live_height` 预留
同样的行数——两者走同一个构建器，所以不可能不一致。

- 队列**不封顶**，积压全部显示；行数用饱和运算（超过 65535 行不会回绕成一个小数）。
- 每帧只构建一次：按“宽度 + 屏幕上哪个对话 + 两个待办集合的确切文本”做指纹记忆，
  内容派生而不是变更计数器——队列是几个模块直接写的普通字段，漏掉一次自增就会
  画出已经不存在的行。测试用“构建次数”这个计数把这个成本钉住
  （`the_pending_rows_are_built_once_per_frame_not_once_per_caller`）。
- 转向消息在上、后续回合在下；代理会话视图显示那个代理自己的两套队列。

## 同槽位的其它行

页脚占的那两行在下列情况被替换（优先级即列出的顺序）：Ctrl+R 搜索行、`!` shell
模式提示、按过一次 Esc 的 `esc again …` 回溯提示、agent 名册选择的提示行。它们都
只在页脚能让位的状态下出现（例如搜索时没有带区打开），且各自只占 1 行。

## 测试对应

`crates/zeroth-ui/src/ui/tests/footer.rs`：

- 布局与模式：`footer_rows_is_zero_without_session_info_and_two_with_it`、
  `footer_rows_keeps_its_row_under_an_open_band`、
  `the_footer_pins_the_permission_mode_at_the_right_edge`、
  `each_permission_mode_warms_with_what_it_runs_unasked`、
  `a_narrow_footer_truncates_the_left_content_never_the_mode`。
- 位置行：`footer_line_names_the_model_and_the_cwd_in_neutral_chrome`、
  `footer_compacts_deep_cwd_to_keep_footer_concise`、
  `footer_line_matches_compact_status_layout`。
- 上下文与用量：`the_footer_shows_the_context_gauge_when_the_window_is_known`、
  `the_footer_gauge_humanizes_the_window_beside_the_share`、
  `the_footer_gauge_shows_a_small_context_bare`、
  `the_footer_omits_the_gauge_without_a_window`、
  `the_footer_gauge_turns_amber_then_red_as_the_window_fills`、
  `the_footer_leaves_the_token_ledger_to_the_usage_page`、
  `an_agent_session_view_gauges_that_agents_own_context`。
- 待办行：`steered_messages_show_above_the_box_until_the_turn_takes_them`、
  `queued_rows_is_zero_empty_and_counts_the_queue`、
  `the_pending_rows_are_built_once_per_frame_not_once_per_caller`、
  `an_agent_session_view_shows_that_agents_own_queue`。
