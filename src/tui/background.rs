//! 后台运行中的 shell：它们的事件，以及通知何时可以浮出的规则
//! （docs/tools/background.md）。
//!
//! 活得比自己的 `wait` 更久的 `bash` 调用——`wait: 0` 启动，或 Ctrl+B 移交——
//! 在启动它的回合结束后继续运行。它有专用通道，永不被换掉（回复通道会被
//! 换），所以中断不会杀死 shell，只有 `/clear` 会显式杀掉它。
//!
//! 一次完成必须到达两个地方，这就是 [`Session::on_bg_event`] 存在的原因：
//!
//! - **模型，立刻。** 进程一退出，注记就放上 registry 的注记牌板。运行中的
//!   agent 因此在下一轮之前看到它：刚被 `kill` 的 shell 在同一回合内就会
//!   被知晓。如果 shell 是*子 agent* 启动的，注记先经 registry 的待输入接缝
//!   交给那个 agent。
//! - **会话，在模型读到它的位置。** `● Background command "…" completed`
//!   单元格等到 in-flight agent 报告已取走注记
//!   （[`Session::settle_delivered_notice`]，由
//!   `StreamEvent::NoticeDelivered` 驱动）。报告在那次请求发出的轮次边界
//!   到达——就在上一轮工具结果之后，流式缓冲为空。没人读过的注记在回合结束
//!   落定（[`Session::settle_bg_completions`]），随下一回合的上下文继续。
//!   在第一个工具边界落定会把生成中途到达的注记放到正在写的调用*之前*，
//!   转录随后声称模型读过它并照旧继续。
//!
//! 没有 in-flight 回合时，模型启动的 shell 的未读完成会触发自动后续回合，
//! 让模型报告结果。
//!
//! 无人看守时停下来**请求输入**的会话以同样方式到达两个受众
//! （docs/tools/bash-tools.md）：琥珀色 `● … is waiting for input` 单元格加上
//! 点名该会话的注记，而 shell 本身继续运行。

use std::time::Instant;

use zeroth::app::{AgentNotice, BgCompletion};
use zeroth::background::BgEvent;

use super::Session;

impl Session<'_> {
    /// 只连续消费已排队的输出和屏幕快照。启动、等待输入和退出事件
    /// 都要先交给主循环结算，整批只申请一次重绘。
    pub(super) fn on_bg_batch(&mut self, first: BgEvent, batch: &mut Vec<BgEvent>) {
        super::event_loop::ready_batch(first, &mut self.conversation.bg_rx, batch, |event| {
            matches!(event, BgEvent::Output { .. } | BgEvent::Screen { .. })
        });
        for event in batch.drain(..) {
            self.on_bg_event(event);
        }
        self.frame.schedule_frame();
    }

    /// 无屏退出前也会逐个清空已排队事件，此处不单独请求绘制。
    pub(crate) fn on_bg_event(&mut self, event: BgEvent) {
        match event {
            BgEvent::Started {
                id,
                command,
                description,
                from_model,
                origin,
            } => {
                self.conversation
                    .bg_clocks
                    .insert(id.clone(), Instant::now());
                self.conversation
                    .app
                    .bg_started(&id, &command, description, from_model, origin);
            }
            BgEvent::Output { id, chunk } => {
                self.conversation.app.bg_output(&id, &chunk);
                self.watch_open_panels();
            }
            BgEvent::Screen { id, text } => self.conversation.app.bg_screen(&id, &text),
            BgEvent::Exited {
                id,
                code,
                killed,
                observed,
            } => self.shell_exited(&id, code, killed, observed),
            // A session with no waiting reader has stopped for input
            // (docs/tools/bash-tools.md). Reported like an exit, except the
            // shell keeps running and keeps its row.
            BgEvent::Waiting { id } => {
                if let Some(waiting) = self.conversation.app.bg_waiting(&id) {
                    self.report_bg_completion(waiting);
                }
            }
        }
    }

    /// Drop a finished shell's clock and either settle silently or report
    /// its completion. `observed` marks the exit the model already read — a
    /// `bash_session` call reported it (`docs/tools/interactive-shell.md`):
    /// the shell leaves the list and nobody is owed a notice.
    fn shell_exited(&mut self, id: &str, code: Option<i32>, killed: bool, observed: bool) {
        self.conversation.bg_clocks.remove(id);
        if observed {
            let _ = self.conversation.app.bg_exited(id, None, false);
            return;
        }
        match self.conversation.app.bg_exited(id, code, killed) {
            Some(completion) => self.report_bg_completion(completion),
            // Already swept by `/clear`: no notice is owed, so the registry
            // does not need to keep the exit claimable.
            None => self.conversation.registry.forget_exit(id),
        }
    }

    /// While a loop/goal panel is open and nothing is in flight or watched,
    /// keep output flowing by pushing the watch deadline a few seconds out,
    /// so the panel is repainted rather than left stale.
    fn watch_open_panels(&mut self) {
        let panels = &self.conversation.app.panels;
        let relevant = panels.active_loop.is_some() || panels.active_goal.is_some();
        if !relevant
            || self.conversation.inflight.is_some()
            || self.conversation.watch_deadline.is_some()
        {
            return;
        }
        self.conversation.watch_deadline =
            Some(tokio::time::Instant::now() + std::time::Duration::from_secs(3));
    }

    /// Tell the model what a background shell did — exited, or stopped to
    /// ask for input — and hold the notice until the model reads it.
    fn report_bg_completion(&mut self, completion: BgCompletion) {
        // A subagent-launched shell reports to its launcher first: the note
        // is queued on that agent's seam and heard at its next round
        // boundary, the same seam a user's chat message rides
        // (docs/input/queue.md). Queueing is the whole job here:
        // `StreamEvent::Steered` records the note on the agent's transcript
        // once the loop actually accepts it, and the session view commits it
        // from there. Recording it here too would put it on the transcript
        // twice — eagerly and again on the echo — permanently, in history,
        // the rollout and every rebuild.
        //
        // A launcher that has already settled cannot hear it; the shared
        // board takes the note instead so the main turn (or the idle
        // follow-up) relays the outcome (docs/agents/agent-tool.md).
        //
        // In either case a companion call may have got there first — a
        // `bashsend` into a session that ended while the model was writing
        // it reports the exit itself, and looking at a session shows the
        // prompt a waiting note would — and then the model already has it:
        // no note, no cell (docs/tools/bash-tools.md *One notice per exit*).
        // The registry decides that under its own lock, atomically with the
        // claim.
        let note = completion.context_text();
        let routed = match &completion.origin {
            Some(origin) => match self.conversation.agent_registry.route_shell_note(
                &origin.agent_id,
                &completion.id,
                &note,
                completion.waiting,
                &self.conversation.registry,
            ) {
                zeroth::agents::Route::Covered => return,
                zeroth::agents::Route::Routed(seq) => Some(seq),
                zeroth::agents::Route::Unheard => None,
            },
            None => None,
        };
        // A routed note belongs to its launcher, never the lead: its cell
        // settles at turn end — unless the agent's own call took the note
        // back first, which retracts the number like a board note's.
        let seq = match routed {
            Some(seq) => seq,
            None => match self.board_notice(&completion, note) {
                Some(seq) => seq,
                None => return,
            },
        };
        self.conversation
            .app
            .defer_bg_completion(completion, Some(seq));
        if !self.conversation.app.turn_active() {
            self.dispatch_after_turn();
        }
    }

    /// Post `note` on the shared notice board, choosing the waiting or exit
    /// flavour. `None` means the registry declined the claim (already
    /// covered), and the caller must not settle a cell.
    fn board_notice(&mut self, completion: &BgCompletion, note: String) -> Option<u64> {
        let registry = &self.conversation.registry;
        if completion.waiting {
            registry.post_waiting_notice(&completion.id, note, completion.from_model)
        } else {
            registry.post_exit_notice(&completion.id, note, completion.from_model)
        }
    }

    /// 落定 in-flight agent 刚刚读到的牌板注记 `seq`
    /// （`StreamEvent::NoticeDelivered`）。被暂存的单元格在**这里**记录，位置
    /// 就是读到它的那次请求的轮次边界，历史与后续上下文因此和线上一致
    /// （docs/tools/background.md）。没有被暂存的单元格（已经落定）时不改变
    /// 任何东西。
    pub(crate) fn settle_delivered_notice(&mut self, seq: u64) {
        if let Some(completion) = self.conversation.app.take_delivered_bg_completion(seq) {
            self.settle_bg_completion(&completion);
        } else if let Some(notice) = self.conversation.app.take_delivered_agent_notice(seq) {
            self.settle_agent_notice(&notice);
        }
    }

    /// 落定每个仍暂存的通知——没有任何 agent 读过的那些——按到达顺序记录：
    /// 先 shell，后 agent。在每个回合结束运行（`StreamDone` 在回执之上、后端
    /// 错误、两种 Esc 结果）和空闲到达时；下一回合的上下文会带着它们继续
    /// （docs/agents/agent-tools.md *One notice per answer*）。
    pub(crate) fn settle_bg_completions(&mut self) {
        for held in self.conversation.app.take_pending_bg_completions() {
            if !self.conversation.retracted(held.seq) {
                self.settle_bg_completion(&held.notice);
            }
        }
        // Background-agent completions settle at the same turn ends — the
        // green `● Agent "…" finished` / red stopped cell — and refresh the
        // recorded group entry so Ctrl+O shows the final response
        // (docs/agents/agent-tool.md).
        for held in self.conversation.app.take_pending_agent_notices() {
            if self.conversation.retracted(held.seq) {
                // An `agentoutput` report took the note back before the lead
                // read it: the cell would show a notice nobody sent. The
                // recorded group entry still learns the final state.
                self.conversation.app.settle_agent_completion(&held.notice);
                continue;
            }
            self.settle_agent_notice(&held.notice);
        }
    }

    /// 记录一条 shell 的完成通知单元格。历史总是记录；显示由整帧从历史
    /// 重绘（不变式 4）。
    fn settle_bg_completion(&mut self, completion: &BgCompletion) {
        self.close_tool_group();
        let _ = self.conversation.app.record_background_notice(completion);
    }

    /// 记录一条后台 agent 的完成通知单元格，先更新它的组条目，让 Ctrl+O
    /// 显示最终回复（docs/agents/agent-tool.md）。
    fn settle_agent_notice(&mut self, notice: &AgentNotice) {
        self.close_tool_group();
        self.conversation.app.settle_agent_completion(notice);
        self.conversation.app.record_agent_notice(notice);
    }
}

impl super::conversation::Conversation {
    /// Whether held note `seq` was taken back off the board unread.
    fn retracted(&self, seq: Option<u64>) -> bool {
        seq.is_some_and(|seq| self.registry.take_retracted(seq))
    }

    /// Ctrl+B on a running command: set the latch the runner's poll loop
    /// reads to hand its child over. When several commands run at once (a
    /// parallel batch), the latch names the call whose hint was drawn — the
    /// first running cell offering the hand-off — so a sibling runner leaves
    /// it alone. Without such a cell (the agent group's wait, the `!` shell)
    /// the latch is global, as it has always been.
    pub(crate) fn move_to_background(&self) {
        match self.app.background_target() {
            Some(call_id) => self.registry.request_background_for(call_id),
            None => self.registry.request_background(),
        }
    }

    /// `x` in the ↓ manager: stop the task. The registry's `Exited` event
    /// then removes the row and commits the stopped notice.
    pub(crate) fn kill_background(&self, id: &str) {
        self.registry.kill(id);
    }
}
