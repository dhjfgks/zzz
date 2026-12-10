# `/usage`：启动以来的 token 与缓存账目

`/usage` 是替换 composer 的只读页，回答“这个进程到目前为止花了多少”：

```text
────────────────────────────────────────
  Usage

  Every request since launch — main session and subagents. Input is
  billed prompt tokens; the cache rows are parts of it.

  Since launch · 12 requests
  Input          1.4M
  Output         206k
  Cache read     1.2M
  Cache write    4.1k
  Cache hit      ██████████░░  85%

  esc close
────────────────────────────────────────
```

它和 `/context` 是**两个问题、两个页面**：`/context` 看“下一次请求的窗口被什么
占着”（分类、Free、Auto-compact、最后一次请求的缓存条）；`/usage` 看“启动以来
累计了多少”。同一份账只在一个地方出现——`/context` 不再画 `Since launch` 行。

## 数据

- 数字来自 `App::usage_since_launch()`（`crates/zeroth-model/src/context_usage.rs`
  的 `UsageLedger`），只累计 **provider 真实上报的** usage 帧；离线演示不上报，
  页面因此写 `no usage reported yet`，不编估算。
- 主会话与每个子代理的帧都计入——这是进程级账目，不是当前上下文。
- `Input` 是计费的 prompt token（含缓存读/写）；`Cache read` / `Cache write`
  是它的子集，blurb 明说，避免看起来像重复计数。
- 缓存行只在 provider 报了相应数字时出现：没有 prompt cache 的后端不写三个 0。
- 命中率取整但不说谎：会进位成 100% 的写 `>99%`，会舍成 0% 的写 `<1%`
  （`theme/views.rs::usage_cache_percent`，与 `/context` 共用）。

## 页面

- 实现：状态在 `crates/zeroth-app/src/app/usage.rs`（只有一个“开着”的标记，
  没有第二份数字），绘制在 `crates/zeroth-ui/src/ui/usage_view.rs`。
- 和 `/export`、`/context` 同一个框架：顶/底横线、标题、块间恰一个空行、
  固定 hint；挤不下时从页面顶部开始舍弃（`docs/ui/view-flow.md`）。
- 每帧从 `App` 重读，所以回合中途到达的 usage 帧下一帧就上屏；没有刷新调用，
  也没有需要失效的签名。
- 只替换输入区，不占 overlay：回合中途打开时，上方正在跑的工具单元格仍然可见
  （`docs/tools/background.md` 的 picker 规则）。
- 键：`Esc` / `Ctrl+C` 关闭；`Ctrl+O` / `Ctrl+D` 放行给两个只读覆盖层，
  页面在它们后面等着（与 `/context` 相同）。
- 只存在于实时区：页面关闭后不留在历史里，也不进 rollout。

## 与页脚的关系

页脚第二行只留上下文占比与后台 shell；`↑ ↓ R W CH%` 这些启动以来的账目原样
搬到了这里（`docs/ui/footer.md`）。常驻区只回答“现在要不要动手”，累计账目
按需查。

## 测试对应

- 命令、开/关、按键归属：`crates/zeroth-app/src/app/tests/usage.rs`。
- 渲染：`crates/zeroth-ui/src/ui/tests/usage_view.rs`
  （`the_page_reports_the_since_launch_ledger`、
  `the_page_says_when_nothing_was_reported`、
  `the_page_omits_cache_rows_without_cache_numbers`、
  `the_page_reserves_its_rows_only_while_open`、
  `the_cache_share_never_reads_as_all_or_none`）。
- 页脚已交出账目：`the_footer_leaves_the_token_ledger_to_the_usage_page`。
- `/context` 已交出 `Since launch` 行：`the_usage_rows_report_the_providers_numbers`。
