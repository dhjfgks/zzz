# Venice：直连 provider 是代理请求的孪生体

随附的 Venice provider 是 Agent Zero 代理请求的一个孪生体。测试
`the_shipped_venice_provider_sends_the_proxys_request_to_venice_itself`
（`crates/zeroth-providers/src/openai/tests.rs`）完全按边界解析它的方式从随附文件
解析出配置，然后断言请求必须带上代理请求带的一切，且不带不该带的：

- `venice_parameters` 表，含与思考模式同步的 `disable_thinking`
  （设置了思考模式就不发 `reasoning`）；
- 会话的 `prompt_cache_key`——Venice 自己的缓存亲和性提示；
- 不带代理路径才有的字段。

为什么要有这个测试：两条路径（直连随附 provider、经代理）各自演化，很容易在
一处加了字段而忘了另一处。把"两者等价"写成断言，任何一边漂移都会红。

## 测试对应

- `crates/zeroth-providers/src/openai/tests.rs` 的 Venice 段；
- `providers.toml` 的 `[providers.venice]` block。
