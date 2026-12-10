# `/donate`：只读的资助地址页

`/donate` 是替换 composer 的**只读页面**：列资助地址，高亮一条，Enter / `c` / 数字键
复制地址。catalog 是常量——打开页面没有要抓取或注入的内容，边界只需调度一帧
（`src/tui/actions.rs`）。

## 页面形状

家族横线、两列内嵌、高亮行的 `❯` 标记、暗色提示。**只显示高亮的那一条地址**，它的编号
标签紧跟顶框，在 caution 与 hint 之上——没有溢出行，否则第一条地址会贴着一条空白横线
（`scripts/smoke/phases/139-shortpages.sh` 在 12 行终端上钉这个）。

它没有任何文本字段，所以打开期间上方可见的运行中单元格保持无按键提示
（`src/tui/actions.rs`）。高度从 `donate_picker_height` 取实际行数，退出/关闭不回收内容，
区域下一次绘制时折叠回 composer（`src/tui/view.rs`）。

## 复制走 `/copy` 的路

纯核心决定复制什么（`Action::CopyDonationAddress` 携带高亮的 `DonationAddress`），
边界做剪贴板写入与确认 toast，复用 `/copy` 自己的剪贴板模块——arboard + OSC 52 回退 +
原生 lease 保活（`src/tui/donate.rs`，`docs/ui/copy.md`）。确认文案说清楚复制了哪一个，
因为"Copied last message"在这里是谎话。

## 测试对应

- `crates/zeroth-app/src/app/tests/donate.rs`、`crates/zeroth-ui/src/ui/tests/donate_view.rs`；
- `scripts/smoke/phases/112-donate.sh`、`139-shortpages.sh`。
