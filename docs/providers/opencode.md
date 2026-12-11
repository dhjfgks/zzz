# OpenCode Go：请求身份与模型级协议

OpenCode Go 的推理 API 按模型提供 Chat Completions、Responses 或 Messages。
前两者使用 `https://opencode.ai/inference/go/openai/v1`，但请求格式不同。
**不被识别的客户端不只是慢一点**：用通用库的
`User-Agent` 会被 Cloudflare 回 `403 error code: 1010`，没有 `x-opencode-session`
会被网关回 `400 MissingSessionID`（服务的说明要求每个 harness 自报名字与版本，
并为每个会话发一个稳定的 session id）。所以这两个头在代码里加、不写进配置
（`crates/zeroth-providers/src/opencode.rs` 的 `request_headers`）：
`User-Agent = zeroth/{APP_VERSION}`，每个会话一个稳定的 `x-opencode-session`。
用户自己写的同名头优先——客户端身份仍是用户的。

## 每个模型可以有自己的 wire

Go 2026-11 起按协议分地址：Chat Completions 与 Responses 都在
`…/inference/go/openai/v1`，Messages 在 `…/inference/go/anthropic/v1`。目录里
`recommended_api` / `api` 写明每个模型该走哪条；Zeroth 用静态行表达同一件事：
`[[providers.opencode_go.models]]` 的 `wire_api`（`providers.toml`）。Muse
Ember 1.1 Free 就是 `wire_api = "responses"`，块本身仍是 Chat——同一个 base，
换的是请求形状。和 DeepSeek 的静态行一样，这一行对同 id 是权威的，live 目录
的事实被它覆盖；拼错的 `wire_api` 被忽略，块的 wire 保持不变。

## Responses 模型需要两处专属适配

Muse 这类 Responses 模型在 Zeroth 里靠两件只有 Responses wire 才做的事：

1. **`phase` 回放**：`message` 条目可能带 `commentary` 或 `final_answer`。
   `responses/replay.rs` 从开块、完成条目与末帧收集，按条目分别保留正文和阶段，
   不把首个阶段套到整轮。带标记的响应按原顺序回放正文、调用和加密推理，
   同一响应内位于调用后的 `commentary` 只去掉阶段字段，文字和位置都保留，
   避免网关拒绝。没有阶段标记的响应沿用原编码，不推断历史消息的阶段。
2. **加密的思考**：`store:false` 下服务端不保存推理状态；会思考的模型即使没有
   显式 effort，也要请求 `include:["reasoning.encrypted_content"]`。
   `ModelConfig::thinks` 从已选模式或静态 reasoning 阶梯获得；显式 `Off` 不加
   include，也不隐式选择一个 effort。已知非思考模型不加。

私有状态仅存在于内存，只有同 provider、同 base、同模型的 Responses 请求会使用；
工具调用参数从当前消息取，不让回放撤销旧参数的裁剪。跨人类轮次会清掉私有状态，
`/resume` 不从旧日志猜阶段。已知限制：尚未实测中途 Ctrl+T 改 effort 是否受
`effort_updates:false` 约束；视频/PDF 输入暂不支持。

## 测试对应

- `config::tests::the_shipped_opencode_muse_row_speaks_responses`：模型级协议、输出上界和默认思考能力。
- `responses::tests::a_reasoning_capability_without_an_effort_still_requests_encrypted_content`：未选档位也请求加密状态。
- `responses::tests::phase_replay_preserves_each_item_and_strips_only_post_call_commentary`：逐条阶段与调用顺序。
- `responses::tests::phased_output_only_replays_on_its_issuing_route_and_uses_current_arguments`：路由隔离与参数裁剪。
- `tests/wire_history.rs` 的 `responses_tool_chain_replays_phases_and_encrypted_state_without_duplicate_calls`：完整后端上的多轮工具链。

## 目录是单独的 base

列表走 Go 自己更丰富的 `/models`（context、模态、Ctrl+T 阶梯），所以它有一个和
chat 端点**不同的 base**（`providers.toml` 的 `api_model_base`）。目录解析读
models.dev 的 `capabilities.reasoning` 对象（`supported` 加精确的 `effort` 阶梯）；
网关的扁平布尔 `capabilities.reasoning: true` 不是这个对象，走不到这个分支
（`crates/zeroth-providers/src/models.rs`）。

## `/usage`

Go 自己的用量页是 `https://opencode.ai/console/go`，`/usage` 在窗口用尽时链到这里。
plan 用量端点是 chat base 的兄弟路径：chat 在 `…/inference/go/openai/v1`，用量在
`…/inference/go/v1/usage`；把同一路径挂起来的代理会拿回自己的 origin（含前缀）
（`crates/zeroth-providers/src/opencode.rs` 的 `usage_url`，
`docs/providers/usage.md`）。
