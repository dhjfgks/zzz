# 把子进程从 TUI 的控制终端上脱开

应用里每条 shell 命令共用一个启动层（`crates/zeroth-runtime/src/subprocess.rs`）：
模型的 `bash` 工具、`run_in_background` 启动、用户的 `!` shell、以及 hook 命令。
它们都必须**从 TUI 的控制终端脱开**。

## 为什么 `stdin(null())` 不够

密码提示符（`sudo`、`ssh`、git 的 credential helper）打开的是 **`/dev/tty`**——控制
终端。它靠进程**会话**继承，不靠任何 fd，所以把 stdin 接到 null 挡不住它：提示符
直接写到屏幕上（盖住运行中的区域），然后阻塞着读事件循环占着的那块键盘，结果是
永远不结束的 `⎿ Running…` 单元格、粘住的会话。

## 辅助 re-exec

做法是 `{exe} __zeroth-detached-exec {cmd}`：进程 `setsid` 离开控制终端、再
`exec sh`。**这个 hook 必须是 `main` 的第一条语句**——它启动的是一个 shell runner，
不是 TUI；必须在碰 stdin/stdout 或启动任何线程（包括 tokio runtime 与光标查询）
之前完成，否则会往调用者的管道里启动一个 TUI，脱开就静默失败了（`src/main.rs`）。

macOS 没有 `setsid` 可执行文件，应用靠自身二进制的辅助 re-exec 给命令分配终端
（CI 在 macOS 上也跑整套闸门，正是为了暴露这类平台巧合，`.github/workflows/ci.yml`）。

## Testing

测试用的辅助程序是 cargo 在运行中测试二进制**旁边**构建出的 `zeroth`
（`test_detach_helper`，`built_binary_beside`）——就是 `main()` 装的那一个，所以测试
能走到没有 `setsid` 的机器上跑的那一层。测试二进制**自己**不能当辅助程序：它的
`main` 是 libtest 的，会跑整套测试而不是命令。二进制还没建出来时函数返回 `None`
——`cargo test` 会建它，单跑 `cargo test --lib` 不会。

## 测试对应

- `crates/zeroth-runtime/src/subprocess.rs` 的 detach 测试；
- `scripts/smoke/` 中后台 shell 与 `!` 的相位。
