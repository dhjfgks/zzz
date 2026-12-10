# 会话自己的模型记录

`config.json` 里按目录存的 `/model` 选择只是**新会话的起点**；一旦会话跑起来，
它实际用的模型由会话自己记录，写进 rollout 的 `model` 边车行。这样同一个目录里
开两个实例，各自保有自己的模型，互不移动。实现在 `src/tui/models.rs`
（`ModelSession::session_selection`、`restore`、`persist`）、`src/tui/recorder.rs`
与 `src/tui/resume.rs`。

## 三层来源，优先级从高到低

1. **环境变量绝不固化**：`ZEROTH_PROVIDER` / `ZEROTH_MODEL` 在启动时读一次，
   决定当前选择，也优先于恢复的会话所记录的模型——但**不写回** `config.json`，
   所以持久化 reasoning 状态不会劫持已保存的默认值。它们和 `ZEROTH_CONTEXT_WINDOW`
   一样，优先于 provider 报告的任何值。
2. **目录记录**（`docs/state/per-directory-state.md`）：`config.json` 按工作目录
   存一条，目录自己的条目优先；首次启动时采用任意位置最后做出的选择并固定为
   本目录的。
3. **会话自身的记录**：实时后端运行的那一对，加上会话对它所知的事实。rollout
   记录它，resume 据此把对话带回同一个后端。dummy（和卡死的测试后端）上是
   `None`——没有东西可恢复。

## 记什么、什么时候写

`recorder` 的 `set_model` 在三种情况下被调用：Ctrl+T 轮换、capability probe 的答案、
resume 带回它自己的记录。`model` 是下一个文件 meta 行携带的后端名；
`selection` 是下一个 `model` 行记录的内容，若与磁盘不同则在后续 sync 时刷出。

`persist` 只在 probe 已给出答案后才写 speed blob（`SpeedSettings::recorded`）：
在此之前写会留下"未列出档位"的空标记，下次启动会把它当成永远不再探测的理由
（`src/tui/models.rs`）。一个真实后端在跑才算 capability 状态有意义——
`live = stall_ms.is_none() && live_cfg.is_some()`。

## resume 怎么带回

`src/tui/resume.rs` 先 `load_session`，同步任务清单，然后 `restore_session_model`
把文件记录的模型带回来——在 recorder 采纳这个文件**之前**，并告诉它这条记录是否
就是会话现在实际在跑的模型。如果记录里带着本会话从未学到的事实，会再 spawn
一次 capability probe：`probe_tx` 之所以被留着，正是因为 probe 不止启动一次
（bootstrap 一次、这种 resume 一次），两条通道分开是为了不让同时打开的 `/model`
选择器混淆结果（`src/tui/conversation.rs`）。

## 测试对应

- `crates/zeroth-model/src/settings.rs` 的目录条目与固定逻辑；
- `scripts/smoke/phases/118-sessionmodel.sh`；
- 与目录状态的交界：`src/tui/models.rs` 模块文档。
