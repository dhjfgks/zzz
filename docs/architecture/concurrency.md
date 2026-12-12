# 并发：先测量再定设计

这一页是并发决策的**测量入口**，被 `src/tui/timing.rs` 引用。原则写在注释里：
**先要数字，再谈设计**（`docs/architecture/concurrency.md`）——一个回合末的
checkpoint、一次 recorder 同步、一帧，都先量出耗时，再决定要不要改并发结构。

## 计时线怎么开

从 TUI 往 stderr 写会破坏 inline viewport，所以 sink 是**文件**：

- `ZEROTH_TIMING=<path>`：追加到那个文件；
- `ZEROTH_TIMING=1`：追加到 `<tmp>/zeroth-timing.log`；
- 未设置、空、或 `0`：什么都不写。

`TimingGuard` 包住被测的区段，退出时写一行。它环境变量门控，默认零开销，
所以能留在热路径上按需打开。

## 第二条消息为什么会等

先看上一轮的 `turn-end` 和 `checkpoint.dispatch-wait`，再看下一轮的
`request.messages` 时间戳。后者标记上下文构建完成，不是网络发包或模型首字。
检查点仍会在派发前保护工作树；状态栏的 `footer.git-status` 只负责显示，
在后台查询，不再挡住输入。同一会话最多跑一个查询，中途又结束一轮或切换
目录时，丢弃旧结果并按最新目录补查一次。

`scripts/smoke.sh --serial 171` 模拟耗时 7 秒的 Git 查询，验证第二轮
在查询返回前已经构建好上下文，并且后续状态刷新仍会完成。

## 相关的并发面

- 多线程核心（一个进程多个会话）：`docs/architecture/multithread-core.md`；
- 并行工具批次：`docs/tools/parallel-tools.md`；
- 后台 shell 与 ↓ 管理器：`docs/tools/background.md`；
- 输入延迟的逐帧测量：`docs/architecture/input-latency.md`。

## 测试对应

`src/tui/timing.rs` 的 guard 与环境变量解析测试。测量数据本身不进断言——它是
决策依据，不是契约。
