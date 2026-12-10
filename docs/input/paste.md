# 粘贴：bracketed paste 与大段折叠

`term::init` 开启 bracketed paste，让真实粘贴作为**单个** `Event::Paste` 到达，
而不是一连串合成按键。这个设置没有回复、不增加 stdin reader（不变量 1 成立）
（`src/term.rs`）。

## 大段折叠成占位符

大段粘贴不原样倒进输入框，而是折叠成一个 `[Pasted Content N chars]` 占位符，
发送时再展开（`src/tui/actions.rs` 的 `Event::Paste` 分支，
`crates/zeroth-text/src/paste.rs`）。理由：几 KB 的文本直接塞进输入框会破坏布局，
也可能是误贴。

## 编辑键要躲开占位符

占位符在正文里算若干字符，但它是一个整体。kill 键删除的是**跨度**，所以必须在
删之前把跨度撑大，躲开占位符的"半个字符"——否则会删出半个占位符。
`TextArea` 的词/行落点因此做成**查询**（`prev_word_boundary` 等），由调用方
`App::kill_span` 取走范围自己删（`crates/zeroth-text/src/textarea.rs`）。

## 图片

粘贴的图片以 `[Image #N]` 占位符出现在正文里，可点击打开（`docs/input/image-paste.md`）。

## 测试对应

- `crates/zeroth-text/src/paste.rs`、`textarea.rs` 的单测；
- `scripts/smoke/phases/026-paste.sh`（tmux `paste-buffer -p` 包上 ESC[200~/201~ 标记，
  断言 1500 字符的粘贴折叠成占位符；短粘贴如模型名则原样进入 `/model` 搜索框）。
