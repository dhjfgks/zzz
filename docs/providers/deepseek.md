# DeepSeek 直连：缓存命中与推理字段

`providers.toml` 里的 `[providers.deepseek]` 是 DeepSeek **自己的** API，不是聚合器：

- base **没有** `/v1` 前缀，chat 与列表路径是 `{base}/chat/completions`、
  `{base}/models`；
- 思考模式用 DeepSeek 自己的 `thinking: {"type": …}` 对象，而不是 OpenRouter 的
  `reasoning`，所以 block 里配 `reasoning_param = "deepseek"`；
- 工具轮次的推理留在内存里，只能在同一条已验证的路由上回放
  （`docs/research/deepseek-adaptation.md`、`docs/architecture/unfinished-replies.md`）。
  跨人类轮次也保留（`WireHistory::restore` 只剥其余路由的推理状态）：官方口径
  要求带工具的请求把历轮 `reasoning_content` 全量回传拼接，剥掉它下一轮渲染
  前缀对不齐上一请求输出端的缓存单元，从第一条工具助手起整段掉缓存
  （测试 `next_human_turn_keeps_chat_text_reasoning_for_the_deepseek_prefix`）。
  注意这只覆盖同一进程里未重建的后端；恢复会话或工具定义刷新后仍按派生
  历史发送（无历轮推理），那一轮起重新积累缓存。

## 缓存命中的顶层拼写

DeepSeek 在**顶层**用 `prompt_cache_hit_tokens` 报缓存读取，它的
`prompt_cache_miss_tokens` 是补数，所以没有写入计数；Kimi 则用顶层的
`cached_tokens`。OpenAI / OpenRouter 把命中放在 `prompt_tokens_details.read` 里。
只读嵌套形态会把 DeepSeek 和 Kimi 的缓存读取当成全新输入计费，让一次命中缓存的
回合显得比实际更慢、更贵。所以解析时优先取**正的**嵌套读数，为 0 时继续读顶层的 `hits`：一些兼容网关会
附上空的 `prompt_tokens_details.cached_tokens: 0`，若把它当成有效的命中数，
顶层正确的 `prompt_cache_hit_tokens` 就被 0 影子覆盖，一次命中缓存的回合被误算成
全新输入——这正是“缓存命中很差”的来源（`crates/zeroth-providers/src/openai.rs`
的 `counts`，测试 `drain_stream_reads_deepseek_and_kimi_cache_hit_spellings` 与
`a_zero_nested_cached_count_does_not_hide_deepseek_hits`）。

## 静态 catalog 兜底

当 provider 自己的 `/models` 不提供答案时，block 的静态 catalog 行给出窗口与
最大输出（`docs/research/deepseek-adaptation.md`）。`[[models]]` 下的共享行让
同一个模型经过网关时仍保留窗口、视觉与推理阶梯——provider 自己的同名行优先。

## 测试对应

- `crates/zeroth-providers/src/openai/tests.rs` 的缓存拼写测试；
- `scripts/smoke/` 中 DeepSeek 相关相位。
