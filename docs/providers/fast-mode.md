# `/fast`：模型列出的速度档位

一些 provider 在模型目录里列出**速度档位**（service tier），`/fast` 就是在这张
梯子上选一档，随请求发送。它和思考模式并排，都是"当前激活模型的能力"的一部分
（`src/tui/models.rs` 的 `active_speed`、`SpeedState`）。没有档位、或能力还未知时
状态是 `None`——未知由 capability probe 查明，而不是当成空列表。

## 状态的三态

保存的 speed 状态（`SpeedSettings::recorded`，`docs/state/session-model.md`）分三种：

- `None`：未知，probe 会去问；
- 空 blob：已知这个模型一个档位都不列；
- 有内容：档位与 `/fast` 的选择。

`persist` 只在 probe 给出答案后才写这个 blob。如果在 probe 之前写，会留下"未列出
档位"的空标记，下次启动就被当成永不探测的理由。

## 延续与恢复

和 `active_thinking` 同样的理由：非用户主动发起的重建必须把档位延续下去
（`src/tui/models.rs` 的 `speed_known`）。resume 时 `with_speed(recorded_speed)` 把
会话带回它当时运行的档位（`src/tui/models.rs`）。每次切换、probe 和启动后都把
`speed_state()` 传给 `App::set_speed`（`docs/state/session-model.md`）。

selected 档位的名字显示在 footer 的思考模式旁边，见 `docs/providers/fast-perm.md`。

## 组成

- 目录解析：`crates/zeroth-providers/src/models.rs` 的 `service_tiers`；
- 请求字段：`crates/zeroth-providers/src/service_tier.rs`；
- 命令：`crates/zeroth-app/src/app/commands/` 的 `/fast`；
- 端到端：`scripts/smoke/phases/117-fastmode.sh`。
