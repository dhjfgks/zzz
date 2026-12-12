# 品牌标记：一张纯表，不是一个色值

品牌标记是**一张纯表**：provider / model / host → `brand::Brand` → 字形 + tone
（`CLAUDE.md`）。永远不要在调用点内联查找，也永远不要新增品牌颜色——tone 是调色板
里的一个角色，不是某个品牌专属的色值（`tests/api_surface.rs` 把 `Brand`、`Tone` 列为
公开面）。

## 纯表的用法

- footer 的模型段以模型的品牌标记开头：例如 qwen 家族戴 `◉`，所以那一行画的不是
  `[lmstudio]` 括号（`scripts/smoke/phases/141-localmodels.sh`）。
- 独立成行的链接：GitHub 与 GitHub 的 PR / issue 链接用分支或 issue 字形（仓库链接分别是 `⎇` 与 `⌂`，
  读者分不清 PR、issue 与仓库），其它 host 用它的品牌字形
  （`crates/zeroth-ui/src/ui/link_line.rs`，`docs/ui/links.md`）。判断是**纯**的：URL 自己
  的路径说明是哪一种。
- tone 是 palette role，渲染时按主题解析成实际颜色，不写死。

## PNG 标记是构建输入

`scripts/brand-logos.sh` 是这些 PNG 怎么做出来的**记录**，再跑一遍必须产出同样的文件：
标记是签入仓库的构建输入，不是运行时下载（`docs/brand-icons.md` 自身）。它需要 `npm`
与 `rsvg-convert`（librsvg），两者都是开发机工具，从不随程序发布。

每个标记是 64×64 的贴图：品牌自己的颜色作底，白色标记居中——终端或启动器里 app 图标
的形状。`scripts/brand-logos.sh --check` 只报告缺什么。

## 测试对应

- `tests/api_surface.rs` 的 `zeroth::brand::{Brand, Tone}`；
- `scripts/brand-logos.sh --check`；
- `scripts/smoke/phases/141-localmodels.sh` 的 qwen 标记断言。
