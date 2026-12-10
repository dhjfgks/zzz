# Copilot 与订阅型登录

Copilot 是**订阅型** provider：用 `/login` 的设备流程登录，没有可粘贴的 key 字段。
所以它不出现在 `/login` 的 API-key 列表里——那份列表只列用 key 认证的 provider，
每行标出 key 变量是否能解析；订阅型 provider 和 key 可选的本机服务都在别处
（`src/tui/config.rs` 的 `provider_choices`，`docs/providers/local-models.md`）。

## 设备流程的生命周期

`/login` 的 worker 在一个专门的通道上一次跑一个：设备流程或本机服务的连接测试。
Esc 用 `CancelToken` 回收它；显示出来的码到期时由页面按帧注入倒计时。退出程序时
必须取消这个 worker——它会停在 poll 上好几分钟，不取消进程就退不出去
（`src/tui/actions.rs` 的 `Flow::Quit` 路径、`src/tui/conversation.rs` 的
`device_expires`）。

## 能力解析的坑

Copilot 的 `capabilities` 对象**同名但不是** Anthropic 的那棵树：它既没有
`image_input` 也没有带 `{supported: bool}` 叶子。把它当 Anthropic 的能力树会把
`true` 读成"不支持"、把缺失的 `image_input` 读成"看不见"
（`docs/providers/claude.md`、`crates/zeroth-providers/src/models.rs`）。

## 测试对应

- `crates/zeroth-providers/src/models.rs` 的 Copilot 目录解析测试；
- `crates/zeroth-providers/src/openai/tests.rs`；
- `src/tui/config.rs` 的 `/login` 行分组。
