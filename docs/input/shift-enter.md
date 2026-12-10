# 输入框里的换行：Shift+Enter、Ctrl+J、Ctrl+G

在输入框里插入换行（而不是提交）有几种键，能力要求不同。

## 依赖终端上报的：Shift+Enter / Ctrl+Enter

`term::init` 在光标查询**之后**、EventStream 存在之前推送 kitty 键盘增强标志
（`DISAMBIGUATE_ESCAPE_CODES`），让终端把 Shift+Enter 报成带修饰的 Enter，而不是
裸的 `\r`；不支持的终端忽略该序列。有意**不**调用 crossterm 的
`supports_keyboard_enhancement()` 探测——它会在从不回应的终端上阻塞长达 2 秒
（`src/term.rs`）。

`InlineViewport` 记录是否真的推送过这个标志，让 `restore` 和 panic hook 只在确实
推过时才弹栈。逃生开关 `ZEROTH_DISABLE_KEYBOARD_ENHANCEMENT`（真值）在 kitty 协议
行为异常的终端上保持增强关闭。

## 通用的：Ctrl+J / Ctrl+G

- **Ctrl+J** 是通用换行键：raw 模式下字节 `0x0A` 解析成 `Char('j')` + CONTROL，
  任何终端都行（`scripts/smoke/phases/023-ctrlj.sh`）。
- **Ctrl+G** 是 `ctrl+enter` 的通用回退：普通控制字符，不需要上报能力。空闲时与
  普通 Enter 一致（提交），回合内与 `ctrl+enter` 一致（排队 + 打断）
  （`docs/ui/redesign.md`）。

## 换行后的输入框

插入换行后输入框长高：第一行显示提示符 `❯ `，续行缩进两格（与 Alt+Enter 同形）。

## 测试对应

- `scripts/smoke/phases/023-ctrlj.sh`（用 Ctrl+J 分隔两行提交，断言 `❯ CCC` 与
  缩进的 `  DDD`）；
- `src/term.rs` 的键盘增强标志测试。
