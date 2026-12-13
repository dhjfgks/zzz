//! 定时唤醒请求：`schedule_wakeup` 工具的类型与执行入口。

use serde::Deserialize;

use crate::args::parse_args;
use crate::outcome::ToolOutcome;

/// `schedule_wakeup` 发出的请求：设置或停止一个 `/loop`，或启动一个新
/// `/goal`。goal 的启动是观察/保命入口（用户离开时模型把当前任务挂成
/// 可见目标），但已有 goal 不能由模型改写或停止；停止仍只能由用户
/// `/goal off` 或轮次上限触发。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeupRequest {
    pub delay_seconds: u64,
    pub prompt: Option<String>,
    pub reason: Option<String>,
    pub stop: bool,
    /// 非空时表示“启动这个新 goal”；普通 loop 请求为 `None`。
    pub start_goal: Option<String>,
}

/// `schedule_wakeup` 用来通知 TUI 事件循环的发送端。
pub type WakeupSink = tokio::sync::mpsc::UnboundedSender<WakeupRequest>;

#[derive(Deserialize)]
struct WakeupArgs {
    #[serde(default)]
    delay_seconds: Option<u64>,
    #[serde(default)]
    prompt: Option<String>,
    #[serde(default)]
    goal: Option<String>,
    #[serde(default)]
    reason: Option<String>,
    #[serde(default)]
    stop: bool,
}

/// 执行一次 `schedule_wakeup` 工具调用：把规范化后的请求转发给 TUI
/// 事件循环。
#[must_use]
pub fn run_wakeup(sink: &WakeupSink, arguments: &str) -> ToolOutcome {
    let args: WakeupArgs = match parse_args(arguments) {
        Ok(args) => args,
        Err(err) => return ToolOutcome::error(err),
    };
    let start_goal = args.goal.filter(|g| !g.trim().is_empty());
    if start_goal.is_some() && args.stop {
        return ToolOutcome::error(
            "goal stop is user-only: the user stops a goal with /goal off; the model may only start a new goal",
        );
    }
    let delay_seconds = if args.stop || start_goal.is_some() {
        0
    } else {
        args.delay_seconds.unwrap_or(60).clamp(60, 3600)
    };
    let req = WakeupRequest {
        delay_seconds,
        prompt: args.prompt.filter(|p| !p.trim().is_empty()),
        reason: args.reason.filter(|r| !r.trim().is_empty()),
        stop: args.stop,
        start_goal: start_goal.clone(),
    };
    let summary = if let Some(objective) = &start_goal {
        format!(
            "Goal started: {objective}. It is user-visible and will keep this turn going after the current work; only the user can stop it (/goal off)."
        )
    } else if req.stop {
        "Loop stop requested.".to_string()
    } else {
        format!("Scheduled wakeup in {}s.", req.delay_seconds)
    };
    if sink.send(req).is_err() {
        return ToolOutcome::error("wakeup receiver is closed");
    }
    ToolOutcome::ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sink() -> (
        WakeupSink,
        tokio::sync::mpsc::UnboundedReceiver<WakeupRequest>,
    ) {
        tokio::sync::mpsc::unbounded_channel()
    }

    #[test]
    fn a_model_may_start_a_goal_but_may_not_stop_one() {
        let (tx, mut rx) = sink();
        let outcome = run_wakeup(&tx, r#"{"goal":"finish the migration"}"#);
        assert!(outcome.ok, "{}", outcome.output);
        let req = rx.try_recv().expect("goal start reaches the TUI");
        assert_eq!(req.start_goal.as_deref(), Some("finish the migration"));
        assert!(!req.stop);

        let outcome = run_wakeup(&tx, r#"{"goal":"finish the migration","stop":true}"#);
        assert!(!outcome.ok, "{}", outcome.output);
        assert!(outcome.output.contains("user-only"), "{}", outcome.output);
        assert!(rx.try_recv().is_err(), "goal stop must not reach the TUI");
    }

    #[test]
    fn a_delay_is_clamped_to_the_documented_range() {
        let (tx, mut rx) = sink();
        let _ = run_wakeup(&tx, r#"{"delay_seconds":1}"#);
        assert_eq!(rx.try_recv().unwrap().delay_seconds, 60);
        let _ = run_wakeup(&tx, r#"{"delay_seconds":99999}"#);
        assert_eq!(rx.try_recv().unwrap().delay_seconds, 3600);
    }

    #[test]
    fn a_stop_request_carries_no_delay_and_says_loop_only() {
        let (tx, mut rx) = sink();
        let outcome = run_wakeup(&tx, r#"{"stop":true}"#);
        assert!(outcome.ok, "{}", outcome.output);
        assert!(outcome.output.contains("Loop stop"), "{}", outcome.output);
        assert!(rx.try_recv().unwrap().stop);
    }
}
