# `/copy`：剪贴板路径与原生 selection 的生命周期

`/copy` 把上一条助手回复送给剪贴板，被 action、registry、`src/tui/actions.rs`、
`src/tui/donate.rs`、`src/tui/secrets.rs`、`crates/zeroth-media` 引用。这一页记**边界那一半**。

## 纯核心 vs 边界

纯核心已经决定**复制什么**——`Action::Copy(text)`；没有可复制内容时，它用自己的
信息 toast 回答，而不是走到边界（`docs/ui/toast.md`）。边界 `Session::copy_to_clipboard`
只做剪贴板 I/O，结果以临时 toast 呈现，**不进 scrollback**。

## 两条剪贴板实现

`crates/zeroth-media/src/clipboard.rs`：

- **arboard**（原生）：Linux 上由绑定 `Clipboard` 生命周期的线程提供 selection，
  所以 `Session` 用一个 `clipboard_lease: Option<ClipboardLease>` 把最近一次 `/copy` 的
  原生 selection **保活到下次复制或退出**——它从不被读取，只为 `Drop`
  （`src/tui/mod.rs`）。
- **OSC 52**：无屏、SSH、tmux 会话里走它（终端把内容写进剪贴板）。CI 在 macOS GUI
  登录下 skip 读取 OSC 52 的相位——那里有原生剪贴板，回退不会触发
  （`docs/export.md`）。

## 复用者

- `/donate`：复制地址，确认文案说清楚复制了哪一个，而不是谎称"复制了上一条消息"
  （`docs/ui/donate.md`）；
- `/export` 的 Copy 目标：走同一个模块（`docs/ui/export.md`）；
- `/secrets` 的 `c`：复制**占位符而非值**，好粘进消息里（`docs/state/secrets.md`）。

## 测试对应

- `crates/zeroth-media/src/clipboard.rs` 的 base64 分帧测试；
- `crates/zeroth-app/src/app/tests/export.rs`；
- `tests/clipboard_macos.rs`（macOS、CI 以 `--ignored` 跑）。
