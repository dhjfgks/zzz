# `@` 文件路径提及：后台搜索与选择器

在输入框敲 `@query`，输入框下方打开一个选择器，列出工作区里模糊匹配 query 的
文件。候选由**后台 worker** 产生，不在 UI 线程上走目录（`src/tui/workers.rs`）。

## worker 怎么走

广度优先遍历 cwd，最多收 `cap` 条：跳过 dotfile 与 `FILE_WALK_DENYLIST` 里的名字，
目录以尾部 `/` 记录。不解析 `.gitignore`——约定的设计就是零依赖。
`truncated` 标记表示"本该列出来的条目被跳过了"，所以一个刚好填满 cap 的目录树仍
算完整；广度优先顺序意味着截断先砍最深的条目。路径只组装一次（目录前缀 + 条目名）。

循环维护 `last_file_query` 做去重：query 没变就不重新走目录
（`src/tui/conversation.rs`）。结果按 query 排序后在带里呈现，每行
`→ name  parent/  File|Dir`，一次五行，顶上一个 `(n/total)` 计数。

## 菜单几何

选择器的高度取实际行数：关闭时 0，无命中时一行占位，否则封顶在菜单最大行数
（更长则滚动）。高度即行数，`live_height` 经 `band_rows` 加上它，`render_live`
精确绘制这么多行，两者天然一致（`crates/zeroth-ui/src/ui/menu.rs`、
`layout.rs`）。

## 测试对应

- `crates/zeroth-text/src/file_search.rs` 的排序测试；
- `crates/zeroth-ui/src/ui/tests/menu.rs`、`crates/zeroth-app/src/app/tests/file_picker.rs`；
- `scripts/smoke/phases/025-atmention.sh`。
