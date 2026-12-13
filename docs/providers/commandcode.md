# Command Code：Provider API 与套餐

Command Code 的模型通过它自己的 **Provider API** 开放，协议是标准的
OpenAI Chat / OpenAI Responses / Anthropic Messages，所以这里没有专用 wire，
只有一条 `[providers.commandcode]` 和一个按模型切换的 `wire_api`。

## 地址与认证

- 聊天与列表：`https://api.commandcode.ai/provider/v1`
  - `/chat/completions`、`/responses`、`/models`
  - Claude 模型只接受 `/messages`，也就是
    `https://api.commandcode.ai/provider/v1/messages`
- 认证：`Authorization: Bearer <key>`；Anthropic wire 用 `x-api-key: <key>`。
  key 从 <https://commandcode.ai/settings/keys> 创建，CLI 与 API 共用同一把。
- `providers.toml` 里 key 读 `COMMANDCODE_API_KEY`，`api_model_base` 与
  `kwargs.api_base` 都指向 `…/provider/v1`。

## 套餐边界

- GOAT、Pro、Max、Team 自带 API 权限，请求从套餐 credits 里按标价扣。
- Go 套餐不能直接打 Provider API：`/alpha/generate` 以外的请求返回
  `403 upgrade_required`（“Your Go plan doesn't include API access”）。Go 的
  key 只被 CLI 的 `/alpha/generate` 接受，那个格式需要另一条 wire，本 provider
  不覆盖。
- 没有套餐的按量 credits 也可以调用 Provider API。

## 模型与协议

`/provider/v1/models` 是实时目录，每条记录带 `supported_endpoints`：

- 大多数模型（GPT、DeepSeek、GLM、Kimi、MiniMax、Qwen、Gemini、Grok…）
  支持 `/chat/completions`，部分同时支持 `/responses`；默认 chat 即可。
- Claude 系列只列 `/messages`，所以 `providers.toml` 为每个 Claude 模型
  写了一行 `wire_api = "anthropic"`。新增 Claude 模型时照抄一行，
  id 与 context 以线上目录为准。
- 少数模型同时支持 `/messages` 和 `/chat/completions`（例如
  `deepseek/deepseek-v4-flash`、`moonshotai/Kimi-K3`）；这里仍走 chat。

目录响应是 OpenAI 形状的 `{object: "list", data: [...]}`；zeroth 的
`/model` 直接解析它，静态行按 id 覆盖名称、上下文与 wire。

目录**不返回 reasoning 能力**，所以 `providers.toml` 给实测过的模型补了静态行：

- `deepseek/deepseek-v4.1-flash`：`low / high / max`（CLI 档位表；直连验证了
  `low`），`vision` 与 1M 窗口。
- `meta/muse-ember-1.1` 与 `:free`：声明 `low / medium / high / xhigh / max`，
  并写 `reasoning_off = false`。2026-12-14 直连复探：服务端枚举是
  `off|low|medium|high|xhigh|max`，`minimal`/`none` 不在枚举内（400），
  `off` 被 Muse 以“不支持关闭思考”400 拒绝，Ctrl+T 因此不提供 Off；
  `low..max` 简单题全部 200 出正文。硬题 + 6000 token 上限下：low/medium/
  xhigh 正常 `stop`，high 截断（reasoning 5346、正文 2685 字符）、max
  reasoning 吃满 5998、正文 0 字符——顶档在小输出上限下有饿死正文的风险。
  两条都走 chat；`:free` 在 12 月 15 日前不扣 credits。
- 供应商块的 `reasoning_param = "reasoning_effort_off"`：Command Code 的 chat
  接口读顶层 `reasoning_effort`，**不是** OpenRouter 的 `reasoning` 对象；
  它的 off 档拼成 `off` 而不是 `none`（DeepSeek 接受 `off`，Muse 两者都不接受）。
  没有这一行，选了档位也会把字段发错。

默认档（不选 effort）在这两个模型上会把输出预算大量花在推理上：Muse 的代码题
6000 token 可以全部用在加密 reasoning 上、正文 0 字符；显式选任何一档
（顶档在小上限下除外，见上）才稳定出正文。
所以 `/model` 里能选档位不是装饰，是费用和延迟的主要开关。

Muse 的推理以 `reasoning_details: [{type: "reasoning.encrypted", …}]` 返回，
不是 `reasoning_content`。Command Code 不强制下一轮回传这些块，但 zeroth 会在
同一路由的工具轮原样回放（`chat_reasoning.rs` + 生产 `drain_stream`）；不回放时
模型可能在下一轮只剩旁白、没有正文。

## 失败与缓存

`advice.rs` 按 host（`api.commandcode.ai`）认这个 provider，把拒绝翻成下一步：

| 状态/代码 | 用户看到的意思 |
| --- | --- |
| `401 authentication_error` | key 无效或已在 Studio 撤销，去 settings/keys 重填 |
| `403 upgrade_required` / “Go plan doesn't include API access” | Go 没有 Provider API 权限；加 extra credits 或升级 |
| `403 MODEL_NOT_IN_PLAN` | 当前套餐不包含这个模型；换模型或升级 |
| `402` / `premium_credits_exhausted` / `insufficient credits` | credits 用尽 |
| `429` | 5 小时或周窗口限流 |
| `413 request_too_large` | 请求超过 32 MiB，去掉较早图片或压缩 |
| `422 cmd_zdr_no_providers` | ZDR 请求没有可用上游 |

`x-cmd-zdr: 1` 请求零数据保留；需要时在 provider 的 `extra_headers`
里加，默认不加。没有 ZDR 上游的模型会返回 `422 cmd_zdr_no_providers`。

## 额度查询

套餐与窗口不在 `/provider/v1`，而在同一个 host 的 alpha 接口：

- `GET /alpha/billing/subscriptions`：`planId`（`individual-goat` 等）、
  `status`、`currentPeriodEnd`、`cancelAtPeriodEnd`。
- `GET /alpha/billing/credits`：`monthlyCredits`（**剩余**）、
  `purchasedCredits`、`freeCredits`，以及 `windowLimits.fiveHour` /
  `weekly` 的 `used`、`cap`、`resetAt`（毫秒）。
- 两个窗口都从第一次使用开始滚动，不是固定时钟。

限制：这两个接口**不返回按模型的 boosted allowance**（DeepSeek V4.1 Flash 的
$100、Muse 的免费期都不在其中），而且结算有延迟；精确到单次请求的费用看
Studio 的 Usage 页。zeroth 目前没有把这两个接口接进 `/usage`，`/usage` 仍只是
本进程的 token 账目（`docs/providers/usage.md`）。

## 使用

```toml
# ~/.zeroth/providers.toml
[providers.commandcode]
api_key_env = "COMMANDCODE_API_KEY"
api_model_base = "https://api.commandcode.ai/provider/v1"
reasoning_param = "reasoning_effort_off"

[providers.commandcode.kwargs]
api_base = "https://api.commandcode.ai/provider/v1"
```

把 key 放进环境变量或 `/login`，然后 `/model` 选 `commandcode/…`。

## 参考

- Provider API 文档：<https://commandcode.ai/docs/provider>
- magpie 的订阅实现（读 `~/.commandcode/auth.json`、套餐额度窗口）：
  `internal/provider/commandcode_plan.go`
- magpie 的订阅插件（浏览器登录、Go 的 `/alpha/generate`）：
  `magpie-community/plugins/packages/commandcode`
