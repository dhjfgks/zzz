# Anthropic Messages wire

`WireApi::Anthropic`（`crates/zeroth-providers/src/config.rs`）对应 Anthropic 的
Messages API：`{api_base}/messages`，typed content blocks 与自己的事件序列
（实现在 `crates/zeroth-providers/src/anthropic.rs`）。认证与请求格式彼此独立——
普通的 API key 也能到达这种格式（`docs/providers/llm.md`）。

## 能力对象怎么读

Anthropic 的 `/v1/models` 在每条记录的 `capabilities` 里给一棵
`{image_input, thinking, effort, …}` 树，叶子是 `{supported: bool}`。判据是**叶子**
而不是键名：`anthropic_capabilities` 要求对象里至少有一个这样的叶子。

这条区分很关键：Copilot 的同名 `capabilities` 对象两个键都没有；某个网关的扁平
布尔对象（OmniRoute 的 `thinking: true`）有键却没有叶子。把这两者当成 Anthropic
的树，会把网关的 `true` 读成"不支持"，把缺失的 `image_input` 读成"这个模型看不见"
（`crates/zeroth-providers/src/models.rs`，`docs/providers/copilot.md`）。

## 提示缓存

需要显式 breakpoint 的 wire 才发缓存断点；省的是 prefill 不是上传
（`docs/providers/prompt-caching.md`）。Messages wire 在自己的模块里实现
`Wire::body` / `drain`，注册点见 `docs/architecture/workspace-crates.md` 附近的
`wires.rs`。

## 测试对应

- `crates/zeroth-providers/src/models.rs` 的 `anthropic_body` 与能力解析测试；
- `crates/zeroth-providers/src/anthropic.rs` 的 wire 单测。
