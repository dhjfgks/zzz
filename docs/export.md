# `/export`：整段对话的导出页

`/export` 是**整段对话版**的 `/copy`（`docs/ui/copy.md`）。它是一个只读的两行页面：

```
❯ 1. Copy to clipboard
  2. Save to file
```

高亮行下面是对该选项的描述，底部有按键提示；选中一项后页面关闭。实现跨
`crates/zeroth-app/src/app/export.rs`（纯意图）、`crates/zeroth-media/src/clipboard.rs`
（剪贴板）与 `src/tui/export.rs`（文件落地）。

- **Copy to clipboard**：走 `/copy` 同一条路径；无屏/无剪贴板环境下用 OSC 52 回退。
- **Save to file**：写到会话的工作目录，文件名由边界决定；空对话也有明确行为
  （`scripts/smoke/phases/122-export.sh` 先测的是空对话）。

它和 `/copy`、`/donate`、`/secrets` 一样是**替换 composer 的 picker**：打开期间，
上方一直可见的运行中单元格保持无按键提示，避免提示与页面抢键
（`docs/ui/usage.md`、`crates/zeroth-app/src/app/status.rs`）。

## 测试对应

- `crates/zeroth-app/src/app/tests/export.rs`；
- `crates/zeroth-ui/src/ui/tests/export_view.rs`；
- `scripts/smoke/phases/122-export.sh`。该相位在 macOS GUI 登录下会 skip——那里有原生
  剪贴板，OSC 52 回退不会触发；原生那一半由 `tests/clipboard_macos.rs` 覆盖
  （CI 在 macOS 上以 `--ignored` 跑）。
