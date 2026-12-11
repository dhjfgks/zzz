//! 把会话进展写进 `App`：通知、钩子单元格、回合回执，以及 toast。
//!
//! 全屏只有一个界面，整帧从历史绘制，所以这里不再有 scrollback 提交。
//! 事件处理器只负责**按顺序写入 `App`**：
//!
//! - 插进来的项先收束前面的流式文本（`App::flush_streaming_segment`），
//!   让那段文本成为独立的历史消息，新项排在它之后。
//! - 打开的 read/search 组先被 [`App::close_tool_group`] 释放，组里的记录
//!   才能按发生顺序落在后续项之前（docs/ui/tool-groups.md）。
//! - 回合回执只记录，绘制交给下一帧的整帧重绘。
//!
//! 另一种“呈现”是 [`Session::toast`]：一行自动消失的提示，只进 `App`，
//! 永不进入历史。headless 运行没有屏幕，提示改写成 stderr 或步骤日志
//! （docs/cli/headless.md）。

use std::time::{Duration, Instant};

use zeroth::app::{App, ToastKind, TurnSummary};
use zeroth::hooks::HookReport;

use super::Session;

/// 临时 toast 在屏幕上停留的时长，到期后由绘制 tick 自行清除。见 docs/ui/toast.md。
const TOAST_TTL: Duration = Duration::from_secs(4);

impl Session<'_> {
    /// 升起一条临时 toast 并设置过期时间：写入文本、记下 `TOAST_TTL` 后的
    /// 截止时刻，并请求一帧把它画出来——调用方随后正常调度帧即可。
    /// 绘制 tick 到期时清除它，未到期则继续为最终清除保留一帧。见 docs/ui/toast.md。
    pub(crate) fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        // headless 什么都不显示：错误 toast 变成 stderr 上的警告，信息 toast
        // 只在 `--verbose` 的步骤日志里（docs/cli/headless.md）。
        if self.screen.is_headless() {
            let error = kind == ToastKind::Error;
            let line = zeroth::headless::toast_line(&text.into(), error, self.headless_verbose);
            super::headless::write(line.as_slice());
            return;
        }
        self.conversation.app.show_toast(text, kind);
        self.conversation.toast_deadline = Some(Instant::now() + TOAST_TTL);
        self.frame.schedule_frame_in(TOAST_TTL);
    }

    /// 释放打开的折叠 read/search 组。组本身已经作为运行中的单元格绘制，
    /// 释放之后，组里的记录才会出现在其余历史中；`App` 返回的历史范围
    /// 只用于旧的内联提交，这里丢弃。
    pub(crate) fn close_tool_group(&mut self) {
        let _ = self.conversation.app.close_tool_group();
    }

    /// 记录一条钩子注记（`● Ran 1 Stop hook` 单元格及其后文），有报告时
    /// 先释放打开的 read/search 组，使组的那一行排在它上面。调用方已经
    /// 收束了它前面的流式文本（docs/tools/hooks.md）。
    pub(crate) fn commit_hook_note(&mut self, label: &str, text: &str, report: Option<HookReport>) {
        if report.is_some() {
            self.close_tool_group();
        }
        self.conversation.app.record_hook_note(label, text, report);
    }

    /// 记录一条一次性通知（错误或系统消息）：先释放组、收束进行中的流式
    /// 片段，再追加记录，因此通知在历史中排在它打断的文本之后。
    /// [`Session::commit_error_notice`] 与 [`Session::commit_system_notice`]
    /// 的公共体，二者只差记录函数。
    fn commit_notice(&mut self, record: fn(&mut App, &str), text: &str) {
        // 通知不属于任何打开的 read/search 组（docs/ui/tool-groups.md）。
        self.close_tool_group();
        let _ = self.conversation.app.flush_streaming_segment();
        record(&mut self.conversation.app, text);
    }

    /// 记录一条红色错误通知（Ctrl+V 剪贴板失败、`/resume` 载入失败）。
    /// 见 docs/input/image-paste.md。
    pub(crate) fn commit_error_notice(&mut self, text: &str) {
        self.commit_notice(App::record_error_message, text);
    }

    /// 记录一条青色系统通知——空 `!` shell 的提示。
    pub(crate) fn commit_system_notice(&mut self, text: &str) {
        self.commit_notice(App::record_system_message, text);
    }

    /// 记录回合回执（`Worked for 12s · …`）：回合的最后一笔，无论正常结束
    /// （`StreamDone`）还是在中断通知之下结束（docs/input/interrupt.md）。
    /// 调用方先落定回合暂存的 background 完成项，它们会排在回执上面
    /// （docs/tools/background.md）。
    pub(crate) fn commit_turn_summary(&mut self, summary: TurnSummary) {
        self.conversation.app.record_turn_summary(summary);
    }
}
