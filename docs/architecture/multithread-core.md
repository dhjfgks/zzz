# 多线程核心：一个进程多个会话

`Cargo.toml` 的 `bench = ["tokio/rt-multi-thread"]` feature 是"N 个会话跑在一个进程里"
的基准开关（`docs/architecture/multithread-core.md`）。默认关闭——`spawn_blocking`
那条路需要 tokio 的多线程 runtime。这个核心的第一个客户是
`zeroth -p --jobs`（`docs/cli/batch.md`）。

## 进程级事实只解析一次

`Host::resolve`（`src/tui/host.rs`）把"一个进程解析一次、每个会话共享"的东西收拢：

- 工作目录与 config home；
- 首次运行的种子写入与迁移（原子）；
- skill 与 agent 的目录遍历；
- settings 快照、secrets、生命周期 hook 文件；
- 模型解析器需要的输入（providers、`.env`、保存的选择）。

批处理器解析一次，所有 worker 共享（`src/tui/batch.rs`）。

## 会话 id 里的序列号

`session_id()` 用纳秒时间戳 + pid + 进程内序列，拼成十六进制。没有 uuid 依赖——
id 从不被解析回来（resume 走路径），只需让并发实例不踩彼此的文件。**序列号**：当
多个会话共用一个进程时，两个线程在同一纳秒启动会落到同一个 rollout 路径上，
序列消除这个碰撞。

## 每个 job 的线程模型

每个 job 是同一个 `headless::run`，跑在自己的 OS 线程、自己的 current-thread
runtime 上；它管自己的线程，从不进入 async mains。共享的只有 config home（读多写少，
种子原子写）和 stdout（thread-local reporter sink 保证不交错，`docs/cli/batch.md`）。

## 测试对应

- `src/tui/host.rs` 的 `session_id` 唯一性测试；
- `src/tui/batch.rs` 的池/并发测试；
- `scripts/smoke/phases/155-batch.sh`。
