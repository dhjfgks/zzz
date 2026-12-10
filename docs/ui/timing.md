# Ask 面板底框里的空闲倒计时

`crates/zeroth-ui/src/ui/ask_view.rs` 引用这一页（`docs/ui/timing.md`）：
`bottom_rule` 画收尾框线，普通情况就是一条框线；**空闲计时运行时**把倒计时嵌进线里。

## 形状

`AskUserQuestion` 的面板等待用户回答。若这一轮长时间没有输入，底框从一条纯线变成
带剩余时间提示的线（时限由纯核心给出的 `remaining: Option<Duration>` 决定）。
`None` 时退回普通框线——计时只在真有空闲时限时出现。

时间是不纯的：倒计时由边界的时钟计算好后作为值传进纯渲染器（`App::set_clock` 模式，
`docs/architecture/environment.md`）。渲染器仍是输入的纯函数。

## 相关的"框线里写字"

`/hooks` 菜单的详情页也把提示与关闭横线留在屏上（`docs/tools/hooks-menu.md`）；
这里用的是同一套"框线本身承载信息"的思路。

## 测试对应

`crates/zeroth-ui/src/ui/tests/` 中 ask 视图的测试。
