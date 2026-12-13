# 用户自己的 provider 层：`~/.zeroth/providers.toml`

随附的 `providers.toml` 嵌在二进制里，是开箱即用的 provider 定义。**不要复制它**：
要加自己的 provider（任意 OpenAI 兼容 API、vLLM 之类的本地服务），在
`~/.zeroth/providers.toml` 写 block。用户层盖在随附层之上：

- 一个新 id 的 block → 新增一个 provider；
- 一个指名已有 provider 的 block → 只改它设置的那些键。

`ProvidersFile::with_user_layer` 做这个叠加。如果重新读取后再也定义不了某个正在
运行的 provider，保留旧定义（避免运行中的会话突然失去 provider）。

## block 的键

文件头逐项写了每个键，这里列要点：

| 键 | 含义 |
| --- | --- |
| `name` | 人类可读标签 |
| `auth` | `api_key`（粘贴 key）、`optional_key`（本机服务），或订阅型方案；决定 `/login` 分组 |
| `wire_api` | 请求形状：默认 chat，另有 `responses` / `anthropic` / `ollama` |
| `drop_params` | 服务端拒绝的顶层字段（`prompt_cache_key`、`stream_options`…），请求组装完后统一剔除 |
| `reasoning_param` | chat wire 从哪个字段读 Ctrl+T 级别：`reasoning`（默认）、`reasoning_effort`、`reasoning_effort_off`（off 拼成 `off`）、`deepseek` |
| `reasoning` / `reasoning_off` | 模型行的档位列表；`reasoning_off = false` 表示服务端拒绝 off 档，Ctrl+T 不提供 Off |
| `api_base` / `api_base_env` / `api_model_base` | 地址、提供地址的环境变量、单独的列表地址 |

每一条 issue 行以 `~` 相对文件名开头，这样 toast 能说明问题来自哪个文件
（`src/tui/config.rs`）。

## 边界

工作目录**永远不参与** provider 解析：`./providers.toml` 不读——它可能在不可信的
检出里，里面的 block 能把存好的 key 在首帧之前重定向到别的主机
（`docs/state/project-config.md`）。带来全新认证形状或 wire 格式的 provider 属于
**功能**而非配置，先讨论再实现（`docs/providers/llm.md`、`CONTRIBUTING.md`）。

## 测试对应

- `crates/zeroth-providers/src/config.rs` 的 `with_user_layer` 测试；
- `scripts/smoke/phases/140-userproviders.sh`。
