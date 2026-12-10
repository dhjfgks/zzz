# 子代理的进展：它说了什么，以及主代理怎么读到

代理跑的时候，它在花名册的活动行上写自己最新的话（`Agent: …`），而主代理用
`agentoutput` 等待时，正在运行的单元格会逐行跟进它做过的事。这一页写这两处
怎么保持一致，以及"代理自己讲述的进展"为什么不是工具调用的堆砌。
簿记在 `crates/zeroth-kernel/src/agents/registry.rs` 与 `mod.rs`（`RunRecorder`），
端到端在 `scripts/smoke/phases/144-agentprogress.sh`。

## 记什么

转发器（forwarder）为每个事件打上 agent id 标签，其 `RunRecorder` 记录：

- 每个调用，以 `Name(args)` 单行形式；
- **每一段后面还有更多工作的文本**，作为一次进度更新——这就是过去被丢掉的
  那些话；
- 每条它读到的消息的标记，放在流宣布那条消息的位置。

最终回复是最后一段没有后续工作的文本；新的工具轮次会结束它。终止事件被暂扣，
等结果记录后才发出——立即发出，或发给正在等待的 `agentoutput`，后者随后报告
结果而不是重复它的完成通知（`crates/zeroth-kernel/src/backend/agents.rs`）。

## 顺序按流，不按转发器的位置

代理的循环跑在转发器前头：转发器还在转发第 N 个调用时，循环可能已经把下一轮
排队的消息取走了。消息的标记要放在**流宣布它的地方**（`announce_read`，
`StreamEvent::Steered`），不是循环取走它时转发器恰好在哪。三类条目——调用、
读到的消息、更新——各自按流携带的顺序落位：一条在 N 个调用之后记下的消息落在
第 N 个调用之前；其中更新又排在它已读的消息之后。每条后记的条目都排在先记的
条目之后，所以游标之后的条目就是时间线自己的尾巴（`timeline`）。

`ProgressCursor` 记三件事：看过多少调用、多少跟进消息、多少更新。等待中的
`agentoutput` 从这里往后续读。

## 活动行：代理说的话也是活动

活动行（`run.activity()`）显示最新的一段话，形如 `Agent: Let me fetch the public
repositories next.`，和 `Bash: …`、`Write: …` 并排，同样暗色、同样裁剪。空段不算；
多段只取最新一段，压成一行（`crates/zeroth-kernel/src/agents/tests.rs` 的
`an_agent_talking_shows_newest_paragraph_on_the_activity_row`，
`crates/zeroth-ui/src/ui/tests/agent.rs` 的 `a_lone_live_agent_shows_what_it_is_saying`）。

## 等待时逐行跟进

`agentoutput` 的 `wait`（秒，缺省 0）决定等多久（`docs/agents/agent-tools.md`）。
等待期间，`registry.progress` 从游标取出未看过的时间线：一行一条，按发生顺序
流进正在运行的单元格（`ToolProgress::Screen`，settled 文本）。单元格的尾巴只有
几行高，所以更新在那里按单行裁切（`report_call` 的形状）；报告里则整条列出。
等待在代理结束、超时、主代理被 Esc 取消或用户按 Ctrl+B 时停止。被 Esc 取消的
等待不交付任何东西，完成通知仍欠着，下一轮照常送达。

## 报告里的进展

`output_report` 的形状：帧行 → 做过什么的**摘要**（每个调用一行
`Name(args)`，保留最新的 `AGENT_REPORT_CALLS_MAX` 条、更早的计数，绝不列输出）
→ 它一路说过的话（整条，最多 `AGENT_REPORT_UPDATE_CHARS`）→ 落定后的最终回答。
一次回答只有一份通知：报告了结局就撤掉对应的完成通知；等待中亲眼看到结束也算
已读。更早没送达的通知会作为"更早的回答"附在后面，最旧在前。

更新在报告里的形状：`AGENT_UPDATE_LABEL`（`Agent`）加首行，其余缩进行首缩进，
空行丢掉——报告里的空行是分节符（`report_update`）。

## 测试对应

- 顺序与落位：`crates/zeroth-kernel/src/agents/tests.rs`
  （`a_report_lists_each_update_where_the_agent_said_it`、
  `a_message_read_after_a_call_is_marked_after_it_however_far_behind_the_forwarder_runs`）；
- 主代理读到的话：`crates/zeroth-kernel/src/agent_tools.rs` 的
  `agentoutput_hands_the_lead_what_the_agent_said_on_its_way`；
- 端到端：`scripts/smoke/phases/144-agentprogress.sh`（前台代理边说边跑两条命令，
  主代理的 `agentoutput` 单元格与 stub 下一次请求里的工具结果都要按位置列出两条更新）。
