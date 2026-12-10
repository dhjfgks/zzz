# 空回复与被截断的回复：回合不能停在这里

报告的问题（`tests/wire_history.rs`）：一轮只带回推理、没有回复文本也没有工具调用，
却被当成答案——回合在摘要处结束，用户只能手打 `continue`。另一类是对话在上限处被
截断。这一页记两者的处理，被 providers、kernel、smoke 引用。

## 空回复：续一轮，并把提示词记下来

一轮没有可见内容时回合**不结束**：下一次请求带一条**续跑提示**，它之后的回复才
结束回合。关键在**这条提示被记进 rollout**——于是之后的 `/resume`、后端重建
（`/model` 切换、Esc-Esc 回溯）都能重现同一条请求，而不是把空回复当成终局
（`tests/wire_history.rs` 的 `an_empty_reply_is_continued_and_that_prompt_is_replayed`）。

## 截断：从记录里回放

被截断的回复保留上限之前说过的内容，再接上续跑提示。第二个用户回合用的是**重建后
的**后端——没有保留的请求对象，就像 `/model` 切换或 `/resume` 之后——所以仅凭记录
就必须重现 provider 当初看到的请求（测试 `a_cut_off_reply_replays_from_records_after_a_backend_rebuild`）。

## 推理回放的边界

工具轮次之后产出的推理留在内存里，但只能在**同一条已验证的路由**上回放
（`docs/providers/chatgpt.md`、`docs/providers/deepseek.md`、`docs/research/deepseek-adaptation.md`）。
路由一变（换 provider、换 model）就不再复用，因为那段推理是上一个模型对自己上下文
的编码。

## 只读不动作与承诺后结束：主对话的行动守卫

空回复与截断之外，还有两种常见的"假完成"：模型读了很久却没有改任何文件，或者
说"现在直接修"然后以文本结束回合。主对话入口（`run_agent_parallel`）带一个
`agent::ActionGuard`：

- 每个工具轮记一次账：`edit`/`write` 一旦出现，本回合不再推动；`read`/`grep`/`glob`
  计数。连续 6/12 个没有修改的工具轮（或只读调用）发一条独立的 `[system]`
  `Action check`——它是单独的消息，不是接在巨大工具输出的尾巴上，模型不会漏读。
- 回合以文本结束时，如果用户要的是修改、本回合没有任何 `edit`/`write`，且模型
  要么承诺了动作、要么在多次只读后用很短的话收尾，就追加一次 `No action yet`
  续写。最多一次；之后让回合结束，用户可以用消息再推。
- **用户插话优先**：结束前先投递排队的 steer/notice；只要有用户消息，就不追加
  合成提示，让用户的话直接进入下一轮。每条 steer 还会重置只读预算，并以它作为
  新的请求意图（`docs/input/queue.md`）。
- 带问号的回复是在等用户，不触发续写；信息性问题、明确的否定（"先别改，
  解释一下"）也不会被推着去改文件。
- subagent 走 `run_agent`，compact 的摘要回合也关闭守卫：它们的最终文本不是
  用户要的代码修改。

## 三种结局

`scripts/smoke/phases/146-emptyreply.sh` 用真实后端 + stub chat-completions 服务器钉住：

- 空回复 → 续一轮，提示词被记录并回放；
- 被截断 → 从记录重建并续跑；
- **根本没有回复**（超时/失败）→ 回合以红色结束，不假装成功。

## 测试对应

`tests/wire_history.rs`；`scripts/smoke/phases/146-emptyreply.sh`；
`crates/zeroth-providers/src/openai.rs`、`responses.rs` 的 drain 测试。

行动守卫：`crates/zeroth-kernel/src/agent/tests.rs` 的
`a_promised_edit_that_never_calls_a_tool_gets_one_continuation`、
`a_short_read_only_answer_on_a_change_request_is_nudged`、
`six_read_only_rounds_earn_one_action_check_note`、
`a_steer_at_a_stalled_completion_is_delivered_instead_of_the_note`、
`a_steer_between_tool_rounds_arrives_before_the_next_request_and_resets_the_budget`、
`multiple_steers_at_a_stalled_completion_are_delivered_in_order`、
`an_escape_at_a_stalled_completion_sends_nothing`、
`an_escape_during_a_tool_round_skips_the_action_note_and_pending_steer`、
`an_escape_after_a_steer_was_delivered_keeps_it_and_adds_no_note`、
`the_stall_guard_belongs_to_the_main_loop_only`、
`the_stall_guard_reads_promises_and_change_requests_in_both_languages`、
`a_steer_resets_the_read_only_budget`。
端到端：`scripts/smoke/phases/169-actionguard.sh` 用真实二进制 + stub 后端跑
三种场景（承诺后结束、承诺中转向、承诺中 Esc）。
