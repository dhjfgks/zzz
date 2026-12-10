# 子代理会话视图的上下文量表

打开某个代理的会话视图时，footer 的上下文量表量的是**屏幕上那份对话**——被查看
的代理，而不是主代理。实现横跨三层：窗口的解析在
`src/tui/models.rs`（`agent_context_window`），注入在 `src/tui/models.rs` 的
`sync_agent_view_context` 与 `crates/zeroth-app/src/app/agent.rs`
（`set_agent_context_window`），选择分母在 `crates/zeroth-app/src/app/context_usage.rs`
（`context_usage_window`），分子由 `crates/zeroth-context/src/agents.rs` 的
`AgentRun` 维护。

## 量的是谁

`App::context_usage_window` 只看有没有 `viewed_agent()`：有，取
`context.agent_context_window`；没有，取主会话的 `context_window`。分子同理，
`AgentRun.context_used` 描述代理自己的 transcript。所以同一个 footer，在主视图
读主会话，在代理视图读代理——各自用各自的窗口、各自最后一条 usage 帧的 `input`
（`crates/zeroth-app/src/app/tests/agent.rs` 的
`the_context_gauge_follows_the_viewed_agent`）。

## 窗口怎么定

代理类型在定义里可以 `model: kimi-k3` 固定模型，也可以继承会话的模型
（`docs/agents/subagents.md`）：

- **继承型**：共享主会话窗口，模型的类型就是当前激活模型，窗口已知。
- **固定型**：本会话从没学过那个模型的窗口——模型列表只为**选中的**模型读取
  token 窗口，固定到别的模型的窗口不在这个会话的知识里。此时只有
  `ZEROTH_CONTEXT_WINDOW` 环境变量覆盖项能给出答案；两者都没有时窗口是
  `None`，视图的 gauge 隐藏，正如未知窗口隐藏主 gauge 一样。
  `set_agent_context_window` 把 `0` 也过滤成 `None`。

`ReplySource::agent_model` 命名为 `pinned_model`——正是 `spawn_subagent_run`
启动时把 client 切过去的那个 `def.model.named()`。所以 footer 绝不会命名一个
代理启动时并没有用的模型（`crates/zeroth-kernel/src/backend/agents.rs` 的
`pinned_model`，`crates/zeroth-kernel/src/stream/source.rs` 的 `agent_model`）。
固定型同时丢掉思考模式（启动一起丢了），footer 只显示模型名；继承型保留模型的
思考模式对（`crates/zeroth-ui/src/ui/footer.rs`）。dummy 与没有定义的后端默认继承。

`src/tui/models.rs` 在切换视图时重算这一切：`agent_context_window(pinned.is_none())`
连同 system prompt、reminder 一起注入。换模型时 `sync_agent_view_context`
再把继承型的窗口同步过去，并记进会话记录（`docs/state/session-model.md`）。

## 分子怎么算

与主会话逐字相同的一条规则（`docs/architecture/token-estimate.md`）：

- 一条 usage 帧的 `input` 是 provider 对**整个重发上下文**的计数，即当时的上下文
  大小。它**替换**前一条，不累加——下一轮的 `input` 已经包含了上一轮的全部内容；
  把逐帧相加得到的是计费总量 `tokens`，不是上下文（`crates/zeroth-context/src/agents.rs`
  的 `usage_frames_seat_the_runs_context_size_and_a_later_frame_replaces_it`）。
- 帧之后加入的东西（回复）用 `estimate_context` 校准估算，每次 settle 重读一遍。
- 本回合一条帧都没有（dummy、provider 不发 usage）时，量表退到对整段 transcript
  的估算（`App::take_turn_summary` 同样的规则）。
- 计数函数只有一个：`estimate_messages_tokens`，每条消息的文本、每张附件一个平坦
  的 `IMAGE_INPUT_TOKENS`、每个工具调用的名字与参数。主会话的 `estimate_context`
  再加 system prompt，子代理对自己的 transcript 调用它——所以两个量表永远不会
  对"一条消息值多少 token"有分歧（`crates/zeroth-model/src/types.rs`）。

## 缓存份额

`AgentRun` 同时记 `cached` 与 `cache_write` 份额，收尾的暗色回执形如
`Done for 59s · 6.1k tokens (2.8k cached)`；代理会话视图提交它，之后的每次重建
和 Ctrl+O 都照这个形状渲染。

## 测试对应

- 窗口选择：`crates/zeroth-app/src/app/tests/agent.rs` 的
  `the_context_gauge_follows_the_viewed_agent`；
- footer 渲染：`crates/zeroth-ui/src/ui/tests/footer.rs` 的
  `an_agent_session_view_gauges_that_agents_own_context`；
- 帧替换：`crates/zeroth-kernel/src/agents/tests.rs`；
- 端到端：`scripts/smoke/phases/111-agentgauge.sh`（强制窗口下画出占比与窗口，
  防止量表继续显示主代理的上下文）。
