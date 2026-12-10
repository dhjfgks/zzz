# 按工作目录存的状态

一批状态**跟着工作目录走**，而不是跟着会话或全局：两处 look 选择、`/model`
选择、`/settings`、权限规则。它们都存在配置主目录里（通常是 `~/.zeroth/`），
以目录为键。这样切到另一个项目时，模型主题与权限设置跟着项目变。
实现在 `src/tui/config.rs`、`src/tui/models.rs` 的模块文档、`src/tui/bootstrap.rs`。

## 文件各管一件事

| 文件 | 内容 |
| --- | --- |
| `config.json` | `/model` 的 (provider, model) 选择，按目录一条（`docs/state/session-model.md`） |
| `settings.json` | `/settings` 的各个旋钮，按目录一条（与 `config.json`、`permissions.json` 并列，见 `docs/state/settings.md`） |
| look 文件 | 两种外观选择 |
| `permissions.json` | 权限规则（`docs/state/permissions.md`） |

没有配置主目录就没有持久化——所有写函数拿到 `None` 路径时直接 no-op，启动永远
不被文件问题挡住。`load_settings_file` 对缺失、不可读、损坏的文件都回默认。

## 「本目录优先，否则采纳并固定」

这是这批状态的核心规则，model 与 look 都一样（`adopt_selection`、`adopt_look`）：

- 目录自己有条目 → 用它；
- 没有 → 把**任意位置最后做出的选择**采纳为这个目录的条目，写回文件
  （只在真的改变时才写）。固定之后，此后在别处的切换不会再移动它。

所以第一次在某个目录启动时会继承你最近的选择，随后它就属于这个目录了。
`Settings::adopt` / `LookFile::adopt` 实现这个判定。

## 单次旋钮的写回

`save_setting` 保存一个轮转过的 `/settings` 旋钮时，重新读文件，只从这个目录的
条目里取 `key` 的值写回。这样：

- 启动时合并进来的环境变量覆盖**不会**被固化；
- 别的目录写下的条目**不会**被这次写覆盖。

读文件时存的是**原始**的 `SettingsFile`（每个目录条目在种子值之上，没有环境变量
合并）；调用方选出 cwd 那条，再在上面叠加 `apply_setting_overrides`。

## 不属于这里的

会话实际运行的模型由 rollout 自己记，resume 带回且不写 `config.json`
（`docs/state/session-model.md`）。环境变量里的选择只用不存。项目目录里
的 `.zeroth` 层属于配置信任问题（`docs/state/project-config.md`），不是这批
按目录的 UI 状态。

## 测试对应

- `crates/zeroth-model/src/settings/tests.rs`；
- `scripts/smoke/phases/109-perdir.sh`。
