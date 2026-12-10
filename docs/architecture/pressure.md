# 系统压力：只在回合在飞时采样

`crates/zeroth-app/src/app/pressure.rs` 是**纯**状态机：不持时钟、不碰 I/O。边界层
（`src/tui/host.rs`）采样 OS，把 `PressureSample` 加会话已运行时长喂给
`PressureMonitor::observe`。这一页被 app、host、conversation、actions 引用。

## 采样什么、多久一次

- **Linux**：直接读 `/proc/pressure/memory` + `/proc/meminfo`；
- **macOS**：`sysctl -n kern.memorystatus_vm_pressure_level`，在一次性 worker 线程上
  跑（不占事件循环）。

间隔：Linux 10 秒（`on_pressure_due` 里按平台选）。开始前 **20 秒**（
`SUPPRESS` 段）压住告警——例如一次繁重的 `/resume` 不该触发。

## 只在回合期间武装

系统压力采样是**回合时间**的事：回合在飞时装一个定时器，回合结束时清掉。空闲时
**绝不**为采样唤醒（`docs/ops/performance.md` 的 idle wakeups）。`Conversation` 里
`pressure_deadline`、`pressure_started_at`、`pressure_monitor` 三个字段承担它，
`on_pressure_due` 武装下一次采样并触发平台 probe。

## 测试对应

`crates/zeroth-app/src/app/pressure.rs` 的状态机测试（抑制窗口、样本分级）；
`scripts/smoke/` 中长回合的相位。
