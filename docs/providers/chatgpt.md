# OpenAI 的两种 wire：Chat Completions 与 Responses

OpenAI 系 provider 说两种请求格式，由 `WireApi` 选择（`crates/zeroth-providers/src/config.rs`）：

- **Chat**（默认）：`{api_base}/chat/completions`，`choices[].delta.content` 的 SSE，
  以 `[DONE]` 结束。绝大多数 OpenAI 兼容端点、DeepSeek、OpenRouter、Cline 都走它。
- **Responses**：`{api_base}/responses`，typed `input` 条目与自己的事件序列
  （`crates/zeroth-providers/src/responses.rs`）。工具调用不是散在 delta 里，而是
  完整到达一个 finished item；空白的开头是一段 output-text delta
  （`tests/wire_history.rs` 的 `responses_tool_round`）。

两种格式都支持推理回放与提示缓存，且工具轮次之后的推理在内存里保留，只能在
**同一条已验证的路由**上回放（`docs/architecture/unfinished-replies.md`）。

## key 怎么解析

`src/tui/config.rs` 的 `resolve_api_key`：禁用的 provider 与禁用的 key 解析为空；
否则读该 provider 自己的变量（先进程环境变量，再 `.env`），回退到通用的
`ZEROTH_API_KEY`。变量改名在 env 文件内部处理，所以存在旧名字下的 token
仍能登录。每个 `/login` 的 API-key 行都标出变量是否能解析出值
（`docs/providers/copilot.md`）。

## 提示缓存与请求字段

注释和正文共用的规则见 `docs/providers/prompt-caching.md`：缓存省的是 prefill，
不是上传。provider 拒绝的顶层字段由 `drop_params` 在请求组装完成后统一剔除
（`docs/providers/user-providers.md`）。

## 测试对应

- `tests/wire_history.rs`（两种 wire 上的工具轮次与推理回放）；
- `crates/zeroth-providers/src/openai/tests.rs`、`responses.rs` 的单测；
- `tests/live_openrouter.rs`（真实 wire，需凭据）。
