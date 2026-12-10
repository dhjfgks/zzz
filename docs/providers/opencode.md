# OpenCode Go：一个必须自报身份的 Chat Completions 端点

OpenCode Go 的推理 API（`https://opencode.ai/inference/go/openai/v1`）在形状上就是
普通的 Chat Completions，但**不被识别的客户端不只是慢一点**：用通用库的
`User-Agent` 会被 Cloudflare 回 `403 error code: 1010`，没有 `x-opencode-session`
会被网关回 `400 MissingSessionID`（服务的说明要求每个 harness 自报名字与版本，
并为每个会话发一个稳定的 session id）。所以这两个头在代码里加、不写进配置
（`crates/zeroth-providers/src/opencode.rs` 的 `request_headers`）：
`User-Agent = zeroth/{APP_VERSION}`，每个会话一个稳定的 `x-opencode-session`。
用户自己写的同名头优先——客户端身份仍是用户的。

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
