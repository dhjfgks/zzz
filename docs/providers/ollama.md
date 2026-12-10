# Ollama wire 与本地服务

`WireApi::Ollama` 是 Ollama 的原生 `/api/chat`：NDJSON 帧、对象形式的工具参数、
`options.num_ctx`（实现在 `crates/zeroth-providers/src/ollama.rs`）。它和"任意
OpenAI 兼容端点"不同——后者走默认 Chat wire。本地服务的连接、地址测试与
`/login` 列表见 `docs/providers/local-models.md`。

## base 与 key

- `base_is_url()` 为假：Ollama 允许裸 `host:port`，`chat_base` 会把 host 补成完整
  URL。
- 模型目录是 `{base}/api/tags`，而不是默认的 `{base}/models`。
- key 是可选的（`optional_key`）：存储了就作为 bearer 发送，因此托管服务或代理
  仍能工作；没有就裸发请求。可选 key 的 provider 不发送缓存断点。

provider 可以用 `api_base_env`（Ollama 的是 `OLLAMA_HOST`）让环境变量提供 base，
解析方式与 key 相同。首帧构建请求时，环境变量覆盖的窗口高于存储值——和 footer
的 gauge 读覆盖项的优先级一致（`src/tui/models.rs`）。

## 窗口进请求

`context` 既是 footer 量表的分母，也是 Ollama wire 发进 `options.num_ctx` 的值
（`src/tui/config.rs`）。视觉能力 `Some(false)` 会让后端在上传前就降级附件，而不是
让 provider 拒掉整个回合；`None` 表示未知、乐观附带（`docs/tools/tools.md`）。

## 测试对应

- `crates/zeroth-providers/src/wires.rs` 的
  `ollama_accepts_plain_hosts_and_reads_its_native_catalog`；
- `crates/zeroth-providers/src/ollama.rs`、`auth.rs` 的单测；
- `scripts/smoke/phases/141-localmodels.sh`。
