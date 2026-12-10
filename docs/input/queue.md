# 回合进行中还能说话：转向与排队

一轮模型回复跑到一半，用户敲了字。有两种用途，走两条互不干扰的通道：

- **转向（steering）**——`Enter`：这条消息交给**正在跑的这个回合**，模型在下一轮
  工具结果之后读到它。
- **排队（follow-up）**——`Tab`：这条消息**另起一个回合**，等当前回合结束再跑。

队列本身是一个 `VecDeque<QueuedTurn>`（`crates/zeroth-app/src/app/queue.rs`）；
转向的跨线程部分在 `crates/zeroth-state/src/steer.rs`（`SteerQueue`），因为
agent 循环跑在自己的线程上；界面上两者都显示在输入框上方，形态一致。

## 转向

1. 回合在流式、且**可以转向**时，`Enter` 走 `steer_draft`：文本记入 ↑ 历史，
   放进应用侧的镜像 `App::steered`，同时压进共享的 `SteerQueue`。
2. agent 循环在**每个轮次开头**（上一轮工具结果已经进上下文）调一次
   `SteerQueue::take`，得到全部待投递消息；位置决定语义：新消息在工具结果之后，
   模型能据此调整下一步。主对话还会在**每个工具轮结束时**再取一次，让用户在
   工具运行期间敲的话在下一轮请求之前就到达，而不是等到再下一个边界。
3. 模型真的收到之后，后端发 `StreamEvent::Steered`，界面把它落成一条**真正的用户
   消息**：先冲刷此前流式出来的助手文本（不变式 4），气泡落在正确的位置，输入框
   上方那一行消失，文字计入本回合的 `↑`。
4. 每条 steer 都是**新的请求意图**：主对话的行动守卫（`docs/architecture/
   unfinished-replies.md`）以它替换上一轮的请求、重置只读预算；拿着插话之前的
   探索次数去催模型改代码是错的。

**哪些回合不能转向**：`!` shell 回合（那边没有对话在等消息）和 `/compact` 回合
（请求是针对固定交接提示词的，塞进用户消息会弄坏摘要）。这两种照旧排队成后续
回合。

**哪些草稿不能转向**：shell 模式下的 `!` 命令（始终本地、独立成回合），以及带
**Ctrl+V 附件**的草稿——转向走的注入通道是纯文本，图片需要真实回合启动时打开的
图片通道。两者都转交排队。

**回合结束却没来取**（模型直接给了最终答案）：等待中的文本成为**下一回合**——
一个批次放到后续队列的**队首**，排在本来就打算晚点跑的 `Tab` 项之前。没有等待项
时什么也不造。唯一的例外是**未完成的回合**：模型以一句"现在直接修"收尾却没有调用
工具时，行动守卫会在结束前先投递排队的 steer——用户的话比合成的提示更该被读到；
这条消息留在本回合里，不会被收回成下一回合。普通的正常完成仍走上面的收回规则。

`Ctrl+B` / Esc 结束等待与转向无关；Esc 的两种中断见 `docs/input/interrupt.md`。

## 排队

`QueuedTurn` 只有两种变体：

| 变体 | 谁产生 | 派发 |
| --- | --- | --- |
| `Messages { texts, images }` | 空闲时的提交（检查点快照未落地时）、`Enter`/`Tab` 在回合中 | 作为一个回合发给模型，批次内以换行拼接 |
| `Shell(command)` | shell 模式的草稿（`!…`） | 作为**单独**回合在本地执行 |

- `Enter` 追加到当前正在攒的 `Messages` 批次（连续回车 = 下一个回合里一起发）；
  **`Tab` 另起一批**，于是它在已排队项之后独立成为一个回合。
- `!` 命令**绝不**与相邻文本合并——下一条回车文本自然另起批次。
- 每回合结束只取**队首**一项（`drain_next_batch`）；批次里的图片路径在派发时走
  图片通道。
- `Alt+Up` 把**最后**一个批次拉回输入区成为可编辑草稿（文本按换行拼回、图片重新
  挂上、`!` 命令回到 shell 模式）；转向消息也用它撤回，由应用侧镜像与共享队列
  协调——尚未投递的才能收回。
- `/clear` 在回合中会清空积压（连同转向镜像）。
- 队列本身**没有上限**，界面上以输入框上方的行数呈现；行进滚动区（放不下时尾随，
  见 `docs/ui/view-flow.md`）。

## `/queue`：逐条取消与召回

`Alt+Up` 只能召回**最后一条**；要取消开头或中间的消息，用 `/queue` 打开待处理
队列面板。它把两类消息按派发顺序列在一起：

1. **本轮转向**（已经交给运行中的回合、但模型尚未读到的 steer）；
2. **后续回合**（`Tab` / 非可转向回合排队下来的消息，以及 shell 条目）。

**一行是一条消息**，不是一批：一个批次里三连 Enter 排进来的三条可以单独取消
中间那条，剩下两条仍作为一个回合派发；取消到批次为空时整批消失。带图片的
批次不拆行——图片挂在批次上，拆开会把附件和文本分开——整批作为一个可取消项。

按键：

| 键 | 行为 |
| --- | --- |
| `↑` / `↓`、`PageUp` / `PageDown`、`Home` / `End` | 移动高亮 |
| `x` / `Delete` | 取消高亮项：从共享队列/后续队列移除，**不**放回输入框 |
| `Enter` | 召回高亮项到输入框（steer 需要先从共享队列移除） |
| `Ctrl+X` | 清空全部待处理项（已投递的 steer 不受影响） |
| `Esc` / `Ctrl+C` | 关闭面板 |

**已经投递的 steer 不能取消**：它已经从缩进行变成 `❯ …` 用户气泡，模型读到
了。后端 `take` 与面板取消的竞态由共享队列的稳定 id 裁决：取消/召回拿着 id
去队列里删，删不到就说明模型已经读了，面板给一句提示并保留该行，等
`StreamEvent::Steered` 把它变成真实消息。

**agent 会话视图**里的 `/queue` 只列主对话的积压；那个视图里的 `Alt+Up` 仍
召回该 agent 自己的待处理消息（`AgentRegistry::take_last_input`）。

`Alt+Up` 保留为“召回最后一条”的快捷方式；`/queue` 是任意一条。

## 与其它功能的关系

- 排队消息进入回合的方式与任何用户消息相同：记入历史、写 rollout、计入用量。
- 恢复会话（`/resume`）时积压的队列不跟着回来：它是本进程的待办，不是对话的一部分
  ——但 `tab` 项的文本已经记进 ↑ 历史，那些会跨会话保留（`docs/input/input-history.md`）。
- 转向的机制对子代理同样存在：agent 会话视图里 `Tab` 排给**那个**代理，`Enter`
  在它运行中时转向它；主会话的队列与它的队列互不相干（`docs/agents/agent-tool.md`）。

## 测试对应

- 队列与转向（纯应用逻辑）：`crates/zeroth-app/src/app/tests/queue.rs`
  （`tab_mid_turn_opens_a_new_follow_up_batch`、
  `drain_next_batch_takes_the_front_batch_in_order_and_empties`、
  `alt_up_pulls_only_the_last_batch_into_the_composer_for_editing`、
  `enter_mid_turn_hands_the_message_to_the_running_turn`、
  `consecutive_enters_steer_in_submission_order`、
  `the_turn_taking_a_message_turns_it_into_a_user_bubble`、
  `a_taken_message_finalises_the_reply_streamed_before_it`、
  `enter_during_a_shell_turn_still_queues_a_follow_up`、
  `a_bang_command_mid_turn_queues_as_a_standalone_shell_entry`）。
- 跨线程队列：`crates/zeroth-state/src/steer.rs`
  （`a_message_is_delivered_once`、`remove_targets_the_id_not_the_text`、
  `clear_drops_only_what_the_loop_has_not_taken`）。
- `/queue` 管理列表（应用逻辑）：`crates/zeroth-app/src/app/tests/queue_menu.rs`
  （`the_rows_lay_steers_before_follow_up_turns`、
  `cancelling_the_first_steer_uses_its_stable_id`、
  `cancelling_the_middle_steer_uses_its_stable_id`、
  `cancelling_the_middle_follow_up_text_keeps_the_rest_of_the_batch`、
  `recalling_the_first_follow_up_entry_edits_it`、
  `recalling_a_middle_steer_asks_the_boundary_by_id`、
  `recalling_a_shell_entry_restores_the_bang`、
  `an_image_batch_is_one_unsplittable_row`、`ctrl_x_clears_both_pending_sets`、
  `the_selection_clamps_when_rows_disappear`、`the_queue_command_opens_the_panel`）。
  渲染：`crates/zeroth-ui/src/ui/tests/queue_menu.rs`
  （`the_panel_lists_every_pending_message_with_the_selection`、
  `a_long_queue_windows_around_the_selection` 等）。
- 行动守卫让位于转向：`crates/zeroth-kernel/src/agent/tests.rs` 的
  `a_steer_at_a_stalled_completion_is_delivered_instead_of_the_note`、
  `a_steer_between_tool_rounds_arrives_before_the_next_request_and_resets_the_budget`、
  `multiple_steers_at_a_stalled_completion_are_delivered_in_order`、
  `an_escape_at_a_stalled_completion_sends_nothing`、
  `an_escape_during_a_tool_round_skips_the_action_note_and_pending_steer`、
  `a_steer_resets_the_read_only_budget`；端到端见
  `scripts/smoke/phases/169-actionguard.sh`。
- 端到端：`scripts/smoke/phases/012-queue.sh`、`013-queueint.sh`、
  `021-tabqueue.sh`、`024-shellqueue.sh`、`029-queueoverlay.sh`、`096-agentqueue.sh`、
  `097-unsteer.sh`、`162-restorequeue.sh`。
