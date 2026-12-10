# 启动横幅的吉祥物

`crates/zeroth-ui/src/ui/header.rs`、theme、status 与 `src/tui/bootstrap.rs` 引用这一页
（`docs/ui/mascot.md`）：启动横幅是名字旁边那只渐变吉祥物，加上 cwd 与提示。

## 选择存在哪

吉祥物是**按目录存的 `/mascot` 选择**（`docs/state/per-directory-state.md`）：目录自己的
选择优先；在这里第一次启动时，采用任意位置最后做出的那个选择，并固定为这个目录的。
它在 header 提交**之前**就位，所以第一帧就画得出来；缺失或损坏的选择退回默认。

## 两种形态与动画

欢迎页有 ASCII / 图片两条分支，共享一个进程级 policy（`ImagePolicy`），测试用同一把锁
串行化（`crates/zeroth-ui/src/ui/tests/header.rs`）。品牌只在空屏之外的欢迎页（F9）出现
一次——工作态状态条不再挂 `◈ Zeroth`，省下的列给 cwd（`docs/ui/redesign.md` §1.11）。

`blocks` spinner 用吉祥物自己的四分之三块字形 `▙ ▛ ▜ ▟`，缺口顺时针走，沿横幅渐变着色：
首帧青、末帧蓝（`crates/zeroth-ui/src/ui/theme/chrome.rs`，`docs/ui/spinner.md`）。
横幅在启动提交进 scrollback，并在每次全量重绘（resize、`/clear`、`/mascot` 切换）时重新
发射到顶部，从而在 scrollback purge 后仍存在。

## 测试对应

`crates/zeroth-ui/src/ui/tests/header.rs`。
