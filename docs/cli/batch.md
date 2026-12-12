# `zeroth -p --jobs FILE`：一个进程里的多个会话

`-p --jobs` 在一个进程里跑多个无屏会话（`src/tui/batch.rs`）。`--jobs` 指向一个
JSONL 文件，每行是一次独立会话；`--concurrency` 限制同时在飞的任务数（`None`
由批处理器选默认值）。这是多线程核心的第一个客户（`docs/architecture/multithread-core.md`）。

[睡觉模式](sleep.md)也可以传 `--jobs`：`zeroth --sleep --jobs jobs.jsonl`。每项独立计时，进入执行循环的任务在结果行内带 `sleep_report`，按 `id` 区分，不能按行号推断完成顺序。

## 每个 job 就是一次 `-p`

每个 job 跑的是同一个 `headless::run`（`docs/cli/headless.md`），在自己的 OS 线程、
自己的 current-thread runtime 上。它管自己的线程与 runtime，从不进入 async mains。

默认最多并发 4 个任务。会话彼此独立，但共享启动时的工作目录，并不隔离文件改动。
实际并发数大于 1 时，启动前向标准错误提示一次；标准输出仍然只有逐行结果。
若任务可能修改同一文件，请使用 `--concurrency 1`。

未指定 `--out-dir` 时不积累每个任务的日志。指定时先缓冲写入同目录临时文件，
成功后再替换正式日志。结果队列容量与实际工作线程数相同，输出消费慢时生产端等待。

结果写入失败时，批处理停止领取新任务，已启动的会话继续收尾。进程返回首个非零退出码；若此前没有失败，输出失败返回 1。中断信号优先于普通失败，分别返回 130（SIGINT）或 143（SIGTERM）。

其他共享资源：

- **config home**：读多写少，首次运行的种子原子写入；
- **stdout**：每个 job 通过自己的 thread-local reporter sink 到达 stdout，所以进程
  不会出现交错的行（`src/tui/headless.rs` 的 `OUTPUT`、`OutputSink`）。普通 `-p`
  运行时这个 sink 是 `None`，`write` 照常写 stdout/stderr。

## 报告事实，不重解析日志

`run_job` 返回 `JobOutcome`：退出码加上批处理器要报告的事实，不必再去解析日志
（`--print` 只关心 `exit_code`）。`run` 是它的薄封装，普通 `-p` 用退出码作进程状态，
批处理调用 `run_job` 拿全部事实。共享的 `Host` 提供批处理器已经解析好的进程级
文件。

## 测试对应

- `src/tui/batch.rs` 的池/并发测试；
- `scripts/smoke/phases/155-batch.sh`；
- `docs/cli/headless.md`（单次无屏运行的输出格式）。
