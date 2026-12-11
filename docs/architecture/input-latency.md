# 输入延迟：按键到重绘之间

这一页记实时区域（composer + 条带 + footer）的逐帧开销优化，被
`layout.rs`、`textarea.rs`、`view.rs`、`keys.rs` 引用。目标：一次按键不被流式回复
压住整整一个 8.33 ms 拍。

## 帧调度分三档（`Session::schedule_for_key`）

- **粘贴突发中的普通键入字符**：先咨询突发检测器，请求一个稍后一拍启动的**宽松**
  帧，而不是立即帧——粘贴的字符绝不走紧急路径把 pty 饱和。
- **随后编辑 composer 的按键**：紧急帧，用自己的 **2 ms** 下限，并把已排队的动画帧
  提前。
- **其他按键**（导航、快捷键、一次运行的起始字符）：保持 120 fps 下限以合并重绘。

流式结束后的绘制要预留**同一个**空闲高度：`live_region_height` 与下一次
`draw_conversation` 用同一份计算（`src/tui/view.rs`），帧因此不会在条带清除时跳动。

## 三笔被消掉的开销

1. **八项计数只采集一次**：`live_rows` 从前采两遍（预算一遍、字段一遍）。现在
   `RowLedger` 一次采齐，公开的 fit 与各字段拼出的高度都从它推导，无法偏离
   （测试 `live_rows_shares_one_set_of_counts_with_the_public_fit`）。
2. **折行缓存共享而非拷贝**：`TextArea::wrapped_rows_shared(width)` 交出
   `Arc<[Range<usize>]>`——一帧里问四到六次，从前每次拷一整份 `Vec<Range>`。现在
   clone 一个 Arc 是 O(1)，只有宽度变了或编辑过才重算。Ctrl+R 高亮直接借这份范围，
   渲染路径不复制草稿（`crates/zeroth-text/src/textarea.rs`，测试
   `wrapped_rows_shared_reuses_one_cache_instead_of_copying_it`）。
3. **时间只注入一次**：墙钟经 `host` 进纯核心，不每个渲染器各读一次。

## 测试对应

- `crates/zeroth-ui/src/ui/tests/layout.rs`、`src/tui/view.rs` 的调度测试；
- `crates/zeroth-text/src/textarea.rs` 的缓存复用测试；
- `scripts/smoke/phases/015-sync.sh`（帧同步）。

## 回复突发：按批折叠，实时增量不跑环底

模型吞吐可以远高于事件循环的逐事件开销。回复分支现在从无界 channel 里**有界
批量**取事件（最多 128 条或 2 ms），按原顺序折叠，然后**只请求一帧**：

- **live-only 批次不跑 `after_iteration`**：`Chunk`、`ThinkingChunk`、
  `ToolCallDelta`、`ToolOutput`、`ToolScreen`、`ToolTitle`、`ToolNote` 只延长
  实时缓冲，不写历史；下一件非 live 事件（`ToolEnd`、`StreamDone`、新轮次）
  再做环底的 recorder/gauge/transcript 同步。
- **流式帧 32 ms（仅正文）**：状态行动画仍是 80 ms；纯文本按约 30 fps 请求帧，
  `MIN_FRAME_INTERVAL` 仍是 120 fps 下限。带工具参数增量（`write` 预览）的批次
  改走**立即帧**——在 120 fps 下限上尽快重绘，不再让文件正文落后模型一拍。
- 一批 128 条/2 ms 的上限保证按键和绘制分支在两批之间有机会运行；紧急按键的
  2 ms 下限不会被一批拖过。

`experiments/throughput/lab.py` 是可运行的端到端吞吐测试：本地 stub 以最快速度
流一个 5000 行的 `write` 给真正的 headless 二进制，量测回合耗时并逐字节校验落盘
文件。同一台机器上，512 字节切片约 0.04 s、64 字节约 0.07 s、16 字节（约 1.6 万
片）约 0.13 s 完成整个回合，文件内容与流出的完全一致。数字随机器变，方向和数量级
稳定。运行：`python3 experiments/throughput/lab.py --lines 5000 --slice 64`。
