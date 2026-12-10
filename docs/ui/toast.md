# Toast：该看见但不该留下的临时行

`crates/zeroth-app/src/app` 多处、`crates/zeroth-ui/src/ui` 多处、`src/tui/commit.rs` 与两个
smoke 相位引用这一页（`docs/ui/toast.md`）。

## 与 commit 的分工

提交（`commit_system_notice`）用于该**留下**的通知：记进历史（Role::System，resize 时重画）、
写进 scrollback，排在它所打断的文本之后（`docs/ui/notices.md`）。

toast 是反面：框体**上方一行、自清、从不进历史**的确认与软拒绝——用户该看见，但不该留下。
典型例子：回合中途运行 `/resume`、`/compact` 时的软拒绝；`/copy` 没有内容时的回答；命令注册
里的各种 `*_USAGE_NOTICE`、`*_BUSY_NOTICE`（`src/tui/actions.rs`，`docs/ui/copy.md`）。

## 生命周期

`TOAST_TTL = 4 s`（`src/tui/commit.rs` 的 `TOAST_TTL`）。`Session::toast` 设置文本、把到期时刻
压到 TTL 之后，并请帧调度器在那时再画一帧——所以当下能显示（调用方调度那一帧），
之后即使没有回合在跑也会自清。draw tick 到期时清掉它，若还滞留就重新计时。

无屏运行时什么都不显示：错误 toast 变成 stderr 的 warning，info toast 是 step 行。

## 几何

toast 占页脚槽位的一行，和 ambient footer、`!command` shell 模式、Ctrl+R 搜索行、花名册
提示共用那一行（`docs/ui/footer.md`、`docs/input/history-search.md`）。主题色里
`toast_error_color` 由 `error_color` 与 `toast_color` 混合而成。

## 测试对应

`crates/zeroth-ui/src/ui/tests/footer.rs`、`tests/palette.rs`、
`crates/zeroth-app/src/app/tests/turn.rs`；`scripts/smoke/phases/033-toast.sh`、
`118-sessionmodel.sh`。
