# `/usage`：会话用量账目

`/usage` 现在打开的是**本进程的 token 与缓存账目**：启动以来的请求数、
input/output、缓存读/写与命中率。设计说明、行格式与测试入口见
`docs/ui/usage.md`；实现分在 `crates/zeroth-app/src/app/usage.rs`（页面状态）与
`crates/zeroth-ui/src/ui/usage_view.rs`（绘制）。

订阅型 provider 的**窗口用量页**（OpenCode Go 的
`…/inference/go/v1/usage`，以及窗口耗尽时链到的 dashboard）尚未实现成独立页面；
端点与 URL 规则见 `docs/providers/opencode.md`。Command Code 的
`/alpha/billing/credits` 与 `/alpha/billing/subscriptions` 同样尚未接入
`/usage`，口径与限制见 `docs/providers/commandcode.md`。
