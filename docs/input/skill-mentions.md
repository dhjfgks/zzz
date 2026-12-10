# `$` 技能提及与选择器

在输入框敲 `$` 打开技能选择器，模糊搜索技能的名字与简介，`Enter`/`Tab` 把技能名
插进草稿，形如 `$commit`。这是对模型的一种**加载请求**：模型从技能描述里得知
`$` 提及语法，因为 `<system-reminder>` 的列表只带花名册，不带斜杠语法——开头的
`/` 永远是内置命令面板，不是 skill（`crates/zeroth-tools/src/tests.rs`）。

## picker 跟随 skills gate

composer 的 `$` picker 只看 **enabled 快照**：那份快照连同 reminder 一起进入
`App::set_skills`，所以 picker 只补全 listing 点名、且 registry 查找会认的提及。
每个改变所提供内容的站点——每回合重扫描、`/skills` 开关、`/settings` 的
Skills/Tools 行、`/model` 切换——都把新快照同步进 `App`
（`src/tui/models/session.rs`，`docs/tools/skills.md`）。

## 已知环境变量不触发

`PATH`、`HOME`、`TMPDIR`……严格大写的已知环境变量不触发选择器——那是 shell
语法。其它大小写照常搜索（`docs/tools/skills.md`）。

## 选择器几何

取实际行数：关闭时 0（光标**离开**提及也算关闭，因为匹配来自实时 token），无命中
时一行 `*No matching skills*`，否则封顶在 `SKILL_MENU_MAX_ROWS`（更长则滚动）加
`(n/total)` 计数；窄终端放不下整条计数时省掉它。和 `/` 面板同一个
`centered_window`，高亮停在中行（`crates/zeroth-ui/src/ui/menu.rs`）。

## 测试对应

- `crates/zeroth-ui/src/ui/tests/menu.rs`；
- `crates/zeroth-app/src/app/tests/skill_picker.rs`；
- `scripts/smoke/phases/079-skillmention.sh`。
