# 思考模式：跨 wire 的推理级别与能力探测

Ctrl+T 切换的是思考级别，但它落到请求里的字段取决于 wire 和 provider
（`crates/zeroth-providers/src/reasoning.rs`）：

- Chat wire 上默认读 OpenRouter 的 `reasoning` 对象；OpenAI 自己的顶层字段是
  `reasoning_effort`；DeepSeek 用 `thinking: {type: …}`（配
  `reasoning_param = "deepseek"`，`docs/providers/deepseek.md`）。
- Anthropic 与 Responses wire 各有自己的形状，由各自的模块负责
  （`docs/providers/claude.md`、`docs/providers/chatgpt.md`）。

`ReasoningParam` 的 `#[serde(other)]` 回退到 `Reasoning`，所以未知取值不会让
配置解析失败。

## 能力探测与持久化

`/model` 选择会把推理状态一起存进 `config.json`：下次运行 Ctrl+T 不必重新拉取
（`src/tui/config.rs` 的 `save_selection`，`docs/state/per-directory-state.md`）。
`unknown` 表示还没探测，`unsupported` 表示该模型不支持——探测由 capability probe
完成，它和 `/model` 选择器用**各自独立的通道**，这样同时打开选择器不会混淆结果
（`src/tui/conversation.rs`）。probe 可能启动不止一次：bootstrap 一次，resume
带回一个本会话从未学到的事实时再一次（`docs/state/session-model.md`）。

非用户主动发起的重建（比如 `/settings` 旋钮触发）会延续实时后端构建时的思考
模式，而不是静默丢掉 Ctrl+T 的选择（`src/tui/models.rs` 的 `active_thinking`）。

## 工具轮次之后的推理

一轮里工具调用之后产出的推理留在内存里，供下一次请求回放——但只能在同一条
已验证的路由上回放，见 `docs/architecture/unfinished-replies.md`。真实 wire 上用
`tests/live_openrouter.rs` 的 `ask_with_reasoning` 逐个模型验证某个级别该不该产出
`ThinkingChunk`（需网络与凭据）。

## 测试对应

- `crates/zeroth-providers/src/reasoning.rs`、`crates/zeroth-model/src/catalog.rs`；
- `crates/zeroth-app/src/app/tests/model_picker.rs`；
- `tests/live_openrouter.rs`（需要 key；没跑就明说没跑）。
