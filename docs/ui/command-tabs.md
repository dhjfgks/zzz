# 命令面板里的技能标签页

`crates/zeroth-ui/src/ui/tests/menu.rs` 的"命令页的标签页"段（`docs/ui/command-tabs.md`）
引用这一页。`/` 命令面板把**内置命令**和**技能**分成两页，用一个 tab 切换。

## 形状

- 内置命令页：列 `COMMANDS` 里的斜杠命令，名字前缀过滤、不区分大小写；
- 技能页：列 discovery 找到的技能，每行以 `$ ` 开头（`band_labels` 返回的标签），
  和 `$` 提及选择器同源（`docs/input/skill-mentions.md`）。

测试 `listed once at {width} columns` 钉住一件事：一个技能在任何宽度下都**只列一次**——
同一个技能既出现在命令面板的技能页、又出现在 `$` band 时，是两套独立入口，不能在
同一页里重复占行。

## 几何

和 `/` 面板共用一个 `centered_window`：关闭时 0 行，否则取实际行数，封顶菜单最大
行数，高亮停在中行，下面一个 `(n/total)` 计数。高度取实际行数意味着
`live_height`、`menu_rows`、`render_live` 三者天然一致（`docs/ui/shortcuts.md`、
`docs/input/file-search.md`）。

## 测试对应

`crates/zeroth-ui/src/ui/tests/menu.rs` 的命令页标签段。
