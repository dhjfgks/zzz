//! 子 agent：它们的事件、名册，以及打开某个子 agent 会话的视图
//! （docs/agents/agent-tool.md）。
//!
//! 模型的 `agent` 工具会在自己的线程上启动侧 agent，它们跑自己的工具循环，
//! 并通过**专用**通道汇报。通道独立是有原因的：agent 的寿命长于回合，
//! 而回复通道会在每次中断和 `/clear` 时被换掉。
//!
//! [`Session::on_agent_event`] 把一个事件折叠进名册条目——页脚名册、运行中的
//! 组单元格和 Ctrl+O 单元格都从那里渲染。全屏视图每帧从历史绘制当前会话，
//! 因此这里只维护 `App` 的记录和顺序，不做增量提交。
//!
//! 有两件事跨出名册：
//!
//! - **权限请求是用户的事，不是名册的事。** 它升起与主回合相同的共享提示并
//!   停在那里；agent 自己的状态在等待期间不变（docs/state/permissions.md）。
//! - **落定的后台 agent 把注记放到共享牌板上**，运行中的主回合在下一轮读到
//!   它，空闲时的完成则启动后续回合——与后台 shell 完全相同的模式。
//!
//! 这里的时钟属于边界：[`Session::tick_agent_roster`] 在绘制前注入每个运行中
//! agent 的耗时，并在 `AGENT_LINGER` 到期后清扫已结束的行——用户正在该
//! agent 的视图里时推迟，离开后重新计满整个 linger。

use std::time::{Duration, Instant};

use zeroth::agents::{AGENT_LINGER, AgentEvent};
use zeroth::app::{AgentNotice, AgentStop, CONNECTION_LOST_NOTICE, ToastKind, ToolStatus, View};
use zeroth::session::RequestUsage;
use zeroth::stream::{AgentChatDelivery, StreamEvent};

use super::Session;

impl Session<'_> {
    /// Handle one message off the agent channel — a subagent's own event,
    /// its settle, or the lead's stop or resume of it (`docs/agents/agent-tools.md`)
    /// — without the idle follow-up dispatch [`Session::on_agent_message`]
    /// adds, so the group drain can run it mid-resolution.
    fn handle_agent_message(&mut self, message: AgentEvent) {
        match message {
            AgentEvent::Stream { id, event } => self.on_agent_event(&id, event, None),
            AgentEvent::Settled {
                id,
                event,
                observed,
                run,
            } => self.on_agent_event(&id, event, Some((observed, run))),
            AgentEvent::Stopped { id } => self.on_agent_stopped_by_lead(&id),
            AgentEvent::Resumed {
                id,
                description,
                agent_type,
                prompt,
            } => self
                .conversation
                .on_agent_resumed(&id, &description, &agent_type, &prompt),
        }
    }

    /// lead 用 `agentkill` 停掉 `id`：像用户按 `x` 一样在本地落定该行，
    /// 但不欠通知——lead 自己的结果已经报告了这次停止。
    fn on_agent_stopped_by_lead(&mut self, id: &str) {
        self.begin_local_agent_settle(id);
        if self.conversation.app.stop_agent_by_lead(id) {
            self.conversation.agent_clocks.remove(id);
            self.conversation.agent_thinking_clocks.remove(id);
            let linger = self
                .conversation
                .app
                .agent(id)
                .map_or(AGENT_LINGER, |run| run.linger());
            self.conversation
                .agent_expiry
                .insert(id.to_string(), Instant::now() + linger);
        }
    }

    /// 把一个子 agent 事件折叠进名册条目。`settle` 是 registry 送达的运行
    /// 落定——`Some(true)` 表示 `agentoutput` 已经报告过它，因此不欠完成
    /// 通知（docs/agents/agent-tools.md）。显示由整帧从记录重绘，这里只维护
    /// 记录与顺序。
    pub(crate) fn on_agent_event(
        &mut self,
        id: &str,
        event: StreamEvent,
        settle: Option<(bool, u64)>,
    ) {
        // 子 agent 的权限请求是**用户**的事，不是名册的事：升起与主回合相同的
        // 共享提示，然后停下——等待期间 agent 自己的状态不变
        // （docs/state/permissions.md）。
        if let StreamEvent::Permission(mut request) = event {
            // 标记**哪个** agent 在问。类型由后端填（标题里的
            // `· from the general-purpose agent`）；只有本通道知道 id，
            // 提示的上下文单元格需要它来区分被查看 agent 自己的批次
            // （docs/state/permissions.md）。
            request.agent_id = Some(id.to_string());
            self.conversation.app.open_permission(request);
            return;
        }
        // 子 agent 的请求也由本会话付费：它的 `usage` 行带着 agent 标记写进
        // lead 的 rollout，位置就是它结束的地方——无论名册随后如何处理该
        // 事件（迟到的事件也一样），provider 反正已经计费
        // （docs/state/rollout-records.md）。
        if let StreamEvent::Usage(usage) = &event {
            self.conversation.recorder.record_usage(RequestUsage {
                after: self.conversation.app.conversation.history.len(),
                usage: *usage,
                agent: Some(id.to_string()),
                compact: false,
            });
        }
        // 用户是否正看着这个 agent 的会话。视图每帧从它的历史绘制，这个判断
        // 只用于决定是否把这个失败归咎于它（toast）。
        let viewing = self.viewing_agent(id);
        // 在落定事件之前把条目的运行时间冻结在当前值（状态终结后逐帧注入
        // 就停止了）——只冻结时间：状态动词只随绘制帧移动，因此落定回合的
        // 摘要仍是视图最后显示的那个动词（docs/ui/status-indicator.md）。
        if let Some(elapsed) = self.conversation.agent_clocks.get(id).map(Instant::elapsed) {
            self.conversation.app.freeze_agent_runtime(id, elapsed);
        }
        // 思考阶段打开：启动它的时钟；显示打开时（`/settings` 的
        // **Hide thinking**，与主会话一样逐阶段读取）再打开 agent 的推理
        // 缓冲——这个判断就是整个门。见 docs/agents/agent-view-streaming.md。
        let opening =
            matches!(event, StreamEvent::ThinkingStart) && self.conversation.show_thinking();
        if matches!(event, StreamEvent::ThinkingStart) {
            self.conversation
                .agent_thinking_clocks
                .insert(id.to_string(), Instant::now());
            self.conversation.app.set_agent_thinking(id, Duration::ZERO);
        }
        // 命令时钟——主回合的 `StatusClocks::command_start`，每个 agent 一份：
        // 在调用的 `ToolStart` 启动，每帧注入为会话视图尾部计数的 `(Ns)`，
        // 即调用自己的运行时间，绝不是 agent 的。这里什么都不移除：哪些
        // 时钟仍然适用由名册 tick 从运行的队列推导
        // （`tick_agent_roster`），因此任何解析路径都不必记住它
        // （docs/agents/agent-view-streaming.md）。
        if matches!(event, StreamEvent::ToolStart { .. }) {
            self.conversation
                .agent_command_clocks
                .insert(id.to_string(), Instant::now());
            self.conversation
                .app
                .set_agent_command_elapsed(id, Duration::ZERO);
        }
        // 重试作废 agent 失败的尝试（docs/providers/offline.md *A connection
        // lost mid-reply*）：在折叠之前撤回，以便知道是否该向用户说明；
        // 折叠自己的撤回随后什么也找不到。它打开的阶段不落定，时钟停止。
        let retracted = if matches!(event, StreamEvent::Retrying { .. }) {
            self.conversation.agent_thinking_clocks.remove(id);
            Some(self.conversation.app.withdraw_agent_attempt(id))
        } else {
            None
        };
        // 落定这个事件结束的阶段——唯一的落定助手，覆盖三个时点：
        // `ThinkingEnd`、后端错误、以及结束时仍在思考的运行。在下面的段落
        // 收束**之前**，因为折叠会把收束的文本记录在该单元格之后
        // （`AgentRun::flush_segment` 在 `apply` 内、最后运行），历史顺序
        // 必须与显示顺序一致。真实后端在打开阶段时已经收束过，缓冲为空时
        // 两者都是 no-op。
        if matches!(
            event,
            StreamEvent::ThinkingEnd | StreamEvent::StreamDone | StreamEvent::Error(_)
        ) {
            self.settle_agent_reasoning(id);
        }
        // 打开阶段：在 agent 自己的记录上打开推理缓冲——`ThinkingStart`
        // 的舞步，`● Thinking…` 头部会占据已落定单元格将要占用的位置
        // （docs/ui/thinking-stream.md）。`AgentRun::apply` 有意不处理它。
        if opening {
            self.conversation.app.begin_agent_reasoning(id);
        }
        // 折叠：把事件应用到 agent 自己的记录上。显示由整帧从这份历史重绘，
        // 这里不再提交任何行。
        let was_final = self
            .conversation
            .app
            .agent(id)
            .is_some_and(|run| run.status.is_final());
        let mut settled = self.conversation.app.apply_agent_settled(
            id,
            &event,
            matches!(settle, Some((true, _))),
        );
        // 失败通知只存在 `run.error` 字段里，历史长度不变——缓存键看不到它，
        // 因此强制下一帧重建被查看 agent 的尾部，红通知才会出现。
        if matches!(event, StreamEvent::Error(_)) {
            self.view.full_tail_dirty = true;
        }
        // 撤回的内容已经不在 agent 的历史里；说明文本为什么先消失，下一帧
        // 会从历史重绘（主视图的规则，`tui::stream`）。
        if viewing
            && let Some(withdrawn) = retracted
            && withdrawn.anything()
        {
            self.toast(CONNECTION_LOST_NOTICE, ToastKind::Info);
        }
        // A message delivered into a settled run reopened it — the lead's
        // `agentsend`, or a message typed in the settle window
        // (docs/input/queue.md) — so the continuation's runtime counts from now,
        // and its row stops counting down to the sweep.
        if was_final
            && self
                .conversation
                .app
                .agent(id)
                .is_some_and(|run| !run.status.is_final())
        {
            self.conversation
                .agent_clocks
                .insert(id.to_string(), Instant::now());
            self.conversation.agent_expiry.remove(id);
        }
        // A background agent completed on its own: the model-facing note
        // goes on the shared board (from_model — its untaken presence at a
        // turn boundary starts the automatic follow-up turn), the notice
        // cell defers to the next safe boundary (docs/agents/agent-tool.md). Every
        // unobserved settle is accounted for with the registry, a notice owed
        // or not, and one an `agentoutput` report already covered posts
        // nothing and records no cell (docs/agents/agent-tools.md *One notice per
        // answer*).
        let mut seq = None;
        if let Some((false, run)) = settle {
            let context = settled.as_ref().map(AgentNotice::context_text);
            match self.conversation.agent_registry.post_notice(
                id,
                run,
                &self.conversation.registry,
                context,
            ) {
                zeroth::agents::NoticePost::Posted(posted) => seq = posted,
                zeroth::agents::NoticePost::Covered => {
                    if let Some(notice) = settled.take() {
                        self.conversation.app.settle_agent_completion(&notice);
                    }
                }
            }
        } else if let Some(notice) = settled.take() {
            // The user's queued message starting a settled agent again, which
            // the lead hears too (docs/agents/agent-tools.md) — not a run's end,
            // which arrives as its settle, naming the run.
            self.conversation.hold_agent_note(notice, id, None);
        }
        // Held until the lead reads the note (`StreamEvent::NoticeDelivered`),
        // so its cell lands where the lead heard it (docs/tools/background.md).
        if let Some(notice) = settled {
            self.conversation.app.defer_agent_notice(notice, seq);
        }
        if let Some(linger) = self
            .conversation
            .app
            .agent(id)
            .filter(|run| run.status.is_final())
            .map(|run| run.linger())
        {
            self.conversation.agent_clocks.remove(id);
            self.conversation
                .agent_expiry
                .insert(id.to_string(), Instant::now() + linger);
        }
    }

    /// 本地落定 `id` 之前要做的记录工作——这条落定不携带 `StreamEvent`，
    /// 因此 [`Session::on_agent_event`] 的折叠不会替它落定思考阶段。
    ///
    /// `AgentRun::interrupt` 自己会收束阶段、流式文本和运行中的调用；这里
    /// 先用会话的时钟落定思考单元格，保证记录顺序（思考在部分回复之前），
    /// 并移除该 agent 的思考时钟。
    ///
    /// **三个入口**都走到这里：名册的 `x`（[`Session::stop_agent`]），以及
    /// 会带走前台组的回合级解析——后端 `Error` 与 Esc 中断。
    fn begin_local_agent_settle(&mut self, id: &str) {
        self.settle_agent_reasoning(id);
    }

    /// 回合级解析即将带走被查看 agent 的前台组时（后端 `Error` 与 Esc
    /// 中断），先做它的本地落定。没有被查看的 agent 时是 no-op。
    pub(crate) fn begin_turn_agent_settle(&mut self) {
        if let Some(id) = self.conversation.viewed_agent_losing_its_turn() {
            self.begin_local_agent_settle(&id);
        }
    }

    /// 关闭一个子 agent 的思考阶段：在**该 agent 自己的**记录上落定
    /// `Thought for … · … tokens` 单元格。
    ///
    /// [`Session::settle_reasoning`] 的兄弟，也是阶段结束所有时点共用的
    /// 落定助手——自己的 `ThinkingEnd`、agent 的后端错误、结束时仍在思考的
    /// 运行，以及用户的 `x`（通过纯的 `AgentRun::interrupt`）。没有打开的
    /// 阶段（显示关闭，或没流过文本）时是 no-op，调用方无需判断。
    fn settle_agent_reasoning(&mut self, id: &str) {
        let secs = self
            .conversation
            .agent_thinking_clocks
            .remove(id)
            .map_or(0, |start| start.elapsed().as_secs());
        let _ = self.conversation.app.finish_agent_reasoning(id, secs);
    }

    /// `id` 的会话是否是当前屏幕上的会话？全屏每帧从历史绘制，这个判断只在
    /// 需要把失败 toast 归到正确视图时使用。
    fn viewing_agent(&self, id: &str) -> bool {
        self.conversation.app.nav.view == View::Conversation
            && self.conversation.app.overlays.agent_view.as_deref() == Some(id)
    }

    /// 在折叠组的解析之前排空子 agent 通道：成员们的终止事件在**后端发出
    /// 解析之前**就已入队，先取它们才能让记录的组条目建立在最终的名册快照上
    /// （docs/agents/agent-tool.md）。聊天续写的开始也因同样原因排空——它
    /// 跟随的运行已经在 registry 结束，其结束事件已经入队。
    pub(crate) fn drain_agent_events(&mut self) {
        while let Ok(message) = self.conversation.agent_rx.try_recv() {
            self.handle_agent_message(message);
        }
    }

    /// `x` on a roster row — the stop, then the clear (`docs/agents/agent-tool.md`).
    ///
    /// The **first** `x` cancels the subagent thread and settles the entry as
    /// interrupted; the row stays, red, for `AGENT_STOPPED_LINGER` (the
    /// entry's own [`linger`](zeroth::agents::AgentRun::linger)) so the
    /// user sees what they stopped. A background agent's stopped notice
    /// settles like a completion (a foreground one resolves with its group
    /// when the backend's wait loop sees the kill), and with nothing in flight
    /// it starts the follow-up turn. The **second** `x` clears that row: the
    /// app hides it and the sweep collects the entry at the next tick.
    pub(crate) fn stop_agent(&mut self, id: &str) -> std::io::Result<()> {
        // 有意比 `viewing_agent` 宽松：*清除*必须把屏幕收回来，即使视图正被
        // 覆盖——它覆盖的视图马上就要不存在了。
        let viewing = self.conversation.app.overlays.agent_view.as_deref() == Some(id);
        // 停止会**本地**解析 agent 运行中的调用——没有事件会带来它的单元格
        // ——所以落定前先把思考阶段记录到该 agent 的记录上
        // （docs/agents/agent-view-streaming.md）。
        self.begin_local_agent_settle(id);
        match self.conversation.app.stop_agent(id) {
            Some(AgentStop::Stopped(notice)) => {
                let stop = self.conversation.agent_registry.kill(id);
                self.conversation.agent_clocks.remove(id);
                // 打开的思考已经通过事件路径同一个助手落定——这里只确保没有
                // 时钟残留下来，在下一个名册 tick 重新武装该阶段。
                self.conversation.agent_thinking_clocks.remove(id);
                let linger = self
                    .conversation
                    .app
                    .agent(id)
                    .map_or(AGENT_LINGER, |run| run.linger());
                self.conversation
                    .agent_expiry
                    .insert(id.to_string(), Instant::now() + linger);
                if let Some(notice) = notice {
                    if stop.watched {
                        // An `agentoutput` waiting on it reports the stop
                        // itself — the lead must not hear it twice
                        // (docs/agents/agent-tools.md *One notice per answer*).
                        self.conversation.app.settle_agent_completion(&notice);
                    } else {
                        // Tagged with the agent and the run it stopped, like
                        // every completion of its: an `agentoutput` that
                        // reports the stop first takes the note back
                        // (docs/agents/agent-tools.md *One notice per answer*).
                        self.conversation
                            .hold_agent_note(notice, id, Some(stop.run));
                        if !self.conversation.app.turn_active() {
                            self.dispatch_after_turn();
                        }
                    }
                }
            }
            // Cleared: the row is already off the roster — expire the entry
            // now so the sweep (which also unregisters it) collects it on the
            // next tick, deferring only while its session view is open.
            Some(AgentStop::Cleared) => {
                self.conversation.agent_clocks.remove(id);
                self.conversation
                    .agent_expiry
                    .insert(id.to_string(), Instant::now());
                // The cleared agent was the session on screen — `App` closed
                // the view with the row, so take the screen back to the main
                // conversation (the Esc-from-the-view repaint).
                if viewing {
                    self.leave_agent_view()?;
                }
            }
            None => {}
        }
        self.frame.schedule_frame();
        Ok(())
    }

    /// 在名册行上按 Enter：把屏幕切到该 agent 自己的会话——从它的记录
    /// 整帧重绘。
    pub(crate) fn enter_agent_view(&mut self) -> std::io::Result<()> {
        // 这个视图的 Ctrl+D 显示的是**被查看类型**的内容——每个类型用
        // `agents/*.md` 正文替换 persona，其 `tools:` 决定是否给它简报——
        // 所以两者在进入时解析，而不是启动时一次（docs/agents/subagents.md）。
        self.conversation.sync_agent_view_context();
        self.repaint_agent_view()
    }

    /// Esc（或在 `● main` 上按 Enter）：回到主会话——从历史整帧重绘，
    /// 进行中的部分回复也在内。被查看 agent 的 linger 由清扫重新武装
    /// （查看期间它的截止时间被一直延后）。
    pub(crate) fn leave_agent_view(&mut self) -> std::io::Result<()> {
        self.repaint_conversation()
    }

    /// 在 agent 会话里按 Enter：把草稿交给该 agent。由 **registry** 决定
    /// 怎么交——只有它知道循环是否还在跑——视图跟随它的答案
    /// （docs/input/queue.md）：
    ///
    /// - **运行中** → 消息进入该 agent 的队列，像主会话的 steered 行一样显示
    ///   在框上方，在下一轮边界到达它的循环。不记录、不在它的记录上声称任何
    ///   内容：`StreamEvent::Steered` 在 agent 真正收到时才做这些。
    /// - **空闲** → 以该消息作为最新用户轮启动续写运行，记录立刻写下，气泡由
    ///   整帧重绘显示——下一层的空闲提交。已经**落定**的 agent 对 lead 是
    ///   新闻：它重新运行的注记像完成一样放上牌板——在 lead 下一轮被读到，
    ///   空闲时则立刻记录——lead 因此不再依据“agent 已失败”行动
    ///   （docs/agents/agent-tools.md）。
    pub(crate) fn agent_chat(&mut self, id: &str, text: &str) {
        match self
            .conversation
            .models
            .backend()
            .spawn_agent_chat(id, text)
        {
            AgentChatDelivery::Queued => {
                self.conversation.app.queue_agent_chat(id, text);
                self.conversation.agent_expiry.remove(id);
            }
            AgentChatDelivery::Started => {
                // registry 重启了一个已落定的运行，它的终止事件已经在通道
                // 上——随落定一起发出，或刚从等待的 `agentoutput` 释放——
                // 但名册可能还没折叠它：Tab 后续由绘制 tick 分发。先折叠，
                // 让条目为这次运行重新打开，而不是在它下面落定，否则会丢掉
                // 这次运行的事件和注记。
                self.drain_agent_events();
                let resumed = self.conversation.app.agent_chat(id, text);
                self.conversation
                    .agent_clocks
                    .entry(id.to_string())
                    .or_insert_with(Instant::now);
                self.conversation.agent_expiry.remove(id);
                if let Some(notice) = resumed {
                    self.conversation.hold_agent_note(notice, id, None);
                }
                // 空闲：现在落定暂存的内容——重启（它不自己启动回合）和排空
                // 折叠出的任何结束——就像 agent 通道自己的分支
                // （`on_agent_message`）。
                if !self.conversation.app.turn_active()
                    && self.conversation.app.has_pending_agent_notices()
                {
                    self.dispatch_after_turn();
                }
            }
            AgentChatDelivery::Declined => self.toast(
                zeroth::i18n::tui::agent_chat_unavailable(),
                ToastKind::Error,
            ),
        }
    }

    /// Dispatch each agent's next **Tab follow-up turn** once its loop has
    /// settled — [`Session::dispatch_after_turn`]'s `flush_next_queued`, one
    /// level down (`docs/input/queue.md`): one entry per settle, in submission
    /// order, each running as its own chat continuation.
    ///
    /// Run from the roster tick rather than from the terminal event's fold,
    /// for the reason the settle window exists at all
    /// ([`crate::agents::AgentRegistry::has_pending_inputs`]): the agent's own
    /// thread may still be starting a continuation for messages its last
    /// round never read, and a follow-up handed over in that window would be
    /// queued *into* that run as a steer rather than being the turn it was
    /// typed as. So the registry — never the roster, which lags it by an
    /// event — is asked whether a new turn can start, and a sweep that finds
    /// no one ready simply comes back next frame. `Declined` can only mean
    /// the slot is gone (a killed agent already dropped its follow-ups), so
    /// the entry is spent either way and nothing loops.
    fn dispatch_agent_followups(&mut self) {
        for id in self.conversation.app.agents_awaiting_followup() {
            if !self.conversation.models.backend().agent_ready_for_turn(&id) {
                continue;
            }
            let Some(text) = self.conversation.app.take_agent_followup(&id) else {
                continue;
            };
            self.agent_chat(&id, &text);
        }
    }

    /// Inject each running agent's elapsed before a draw (so the roster's
    /// counters tick), then arm and run the linger sweep over the finished ones.
    ///
    /// The arming is deliberately self-healing over *every* settle path — a group
    /// resolution, an Esc interrupt, a backend error, an `x` — so no path can
    /// strand a finished row on the roster.
    pub(crate) fn tick_agent_roster(&mut self) {
        // A settled agent with a Tab follow-up waiting starts it now — before
        // the linger sweep below, which would otherwise drop the row (and the
        // queue with it) out from under a message the user is watching.
        self.dispatch_agent_followups();
        for (id, started) in &self.conversation.agent_clocks {
            self.conversation
                .app
                .set_agent_runtime(id, started.elapsed());
        }
        // The open thinking phases' elapsed, the same injection: cleared
        // first, so an agent whose phase ended (its clock is gone) drops the
        // `Thinking for Ns` clause instead of freezing it
        // (`docs/agents/agent-view-streaming.md`).
        self.conversation.app.clear_agent_thinking();
        for (id, started) in &self.conversation.agent_thinking_clocks {
            self.conversation
                .app
                .set_agent_thinking(id, started.elapsed());
        }
        let now = Instant::now();
        let settled: Vec<(String, std::time::Duration)> = self
            .conversation
            .app
            .agents()
            .iter()
            .filter(|run| run.status.is_final())
            .map(|run| (run.id.clone(), run.linger()))
            .collect();
        for (id, linger) in settled {
            self.conversation
                .agent_expiry
                .entry(id)
                .or_insert(now + linger);
        }
        // Sweep finished agents whose linger expired — deferred while the user is
        // inside that agent's session view (the deadline pushes forward, so
        // leaving restarts the full linger), and a timer whose agent reopened (a
        // chat continuation) is dropped. Only the **row** goes: the registry
        // keeps the agent's conversation and the roster retires its entry, so
        // the lead can still resume it (docs/agents/agent-tools.md *Retention*).
        let super::conversation::Conversation {
            agent_expiry,
            app,
            agent_thinking_clocks,
            ..
        } = &mut self.conversation;
        agent_expiry.retain(|id, deadline| {
            if app.agent(id).is_none_or(|run| !run.status.is_final()) {
                return false;
            }
            if app.overlays.agent_view.as_deref() == Some(id.as_str()) {
                *deadline = now + app.agent(id).map_or(AGENT_LINGER, |run| run.linger());
                return true;
            }
            if now >= *deadline {
                app.remove_agent(id);
                agent_thinking_clocks.remove(id);
                return false;
            }
            true
        });
        // The running commands' elapsed, the same clear-then-inject — after
        // the sweep, so a swept agent's clock goes with it. Which clocks still
        // apply is **derived** from the roster, never tracked at each
        // resolution: a clock whose agent no longer has a running front call
        // — the call resolved on any of its four events, the run settled or
        // was stopped, the row swept — is dropped here, so no resolution path
        // has to remember to remove it (the thinking clock has one settle
        // helper to hang its removal on; a command has no such single
        // point). A resolved command's `(Ns)` thus drops rather than
        // freezes, and the next call's `ToolStart` starts from zero.
        self.conversation.app.clear_agent_command_elapsed();
        let app = &self.conversation.app;
        self.conversation.agent_command_clocks.retain(|id, _| {
            app.agent(id).is_some_and(|run| {
                run.tool_queue
                    .front()
                    .is_some_and(|call| call.status == ToolStatus::Running)
            })
        });
        for (id, started) in &self.conversation.agent_command_clocks {
            self.conversation
                .app
                .set_agent_command_elapsed(id, started.elapsed());
        }
    }
}

impl Session<'_> {
    /// The subagent channel's branch: handle the message, then — with nothing
    /// in flight and a settled background agent's note waiting — settle it at
    /// once and start the automatic follow-up turn (the background-shell
    /// pattern).
    pub(crate) fn on_agent_message(&mut self, message: AgentEvent) {
        self.handle_agent_message(message);
        if !self.conversation.app.turn_active() && self.conversation.app.has_pending_agent_notices()
        {
            self.dispatch_after_turn();
        }
        self.frame.schedule_frame();
    }
}

impl super::conversation::Conversation {
    /// A foreground group's members are settled — arm their linger sweeps (a
    /// background group's keep running).
    pub(crate) fn settle_group_members(&mut self, ids: Vec<String>) {
        let now = Instant::now();
        for id in ids {
            self.agent_clocks.remove(&id);
            // `or_insert`: a member the user already stopped is counting down
            // its own (longer) linger — the group's resolution must not
            // restart it, let alone shorten it to the natural one.
            if let Some(linger) = self
                .app
                .agent(&id)
                .filter(|run| run.status.is_final())
                .map(|run| run.linger())
            {
                self.agent_expiry.entry(id).or_insert(now + linger);
            }
        }
    }

    /// Is the thinking display on? The `/settings` **Hide thinking** knob,
    /// read per phase — so flipping it mid-session takes effect on the very
    /// next one, exactly as the main session reads it (`docs/state/settings.md`).
    fn show_thinking(&self) -> bool {
        self.app.settings().show_thinking()
    }

    /// 回合即将**本地**落定被查看 agent 时的那个 agent——它是运行中的前台组
    /// 成员，后端错误或 Esc 会让 `App::resolve_live_agent_group` 中断它。
    /// 没有打开 agent 视图、被查看 agent 不在该组、或它已经落定时返回
    /// `None`：没有任何东西正从屏幕下被拿走，视图不欠任何记录。
    fn viewed_agent_losing_its_turn(&self) -> Option<String> {
        // 只有真正在途的回合才会走到 `App::resolve_live_agent_group`——
        // `fail_stream` 和 `interrupt_turn` 否则都会提前返回；没有落定跟在
        // 后面的预收束会提前记录思考，打乱它与后续文本的顺序。
        if !self.app.is_streaming() && !self.app.turn_active() {
            return None;
        }
        let id = self.app.overlays.agent_view.clone()?;
        let live = self.app.agent_group()?;
        if !live.ids.contains(&id) {
            return None;
        }
        self.app
            .agent(&id)
            .filter(|run| !run.status.is_final())
            .map(|_| id)
    }

    /// Put `notice` on the shared board for the lead, tagged with agent `id`
    /// so a report of its answer can take it back, and hold its cell until
    /// the lead reads it (docs/tools/background.md *Where a notice lands*). A
    /// completion is a note whose unread presence at a turn's end starts the
    /// follow-up turn; a [`resumed`](AgentNotice::resumed) one is not — the
    /// run it announces has nothing to answer yet, and its own completion
    /// notice brings that turn — and the registry posts it only while that
    /// run is going: one already over, or stopped by the lead, owes neither
    /// the note nor its cell (docs/agents/agent-tools.md *A resume is news when it
    /// starts*).
    ///
    /// A completion is tagged with `run`, the run it ended — for the user's
    /// stop, the run `kill` reported — never with whichever run is going when
    /// it posts (docs/agents/agent-tools.md *A report covers one run*). An end that reached
    /// the loop without its settle, which no backend sends, goes untagged: a
    /// report never takes it back, so the lead may read that answer twice,
    /// but never under another run's number.
    fn hold_agent_note(&mut self, notice: AgentNotice, id: &str, run: Option<u64>) {
        let context = notice.context_text();
        let posted = if notice.resumed {
            self.agent_registry
                .post_resume_notice(id, &self.registry, context)
        } else {
            Some(self.registry.post_agent_notice(context, id, run))
        };
        if let Some(seq) = posted {
            self.app.defer_agent_notice(notice, Some(seq));
        }
    }

    /// The lead resumed `id` with `agentsend`: its row comes back — or, still
    /// lingering, stays — and its clock starts over for the continuation,
    /// whose first round announces the message (`docs/agents/agent-tools.md`).
    fn on_agent_resumed(&mut self, id: &str, description: &str, agent_type: &str, prompt: &str) {
        self.app.resume_agent(id, description, agent_type, prompt);
        self.agent_clocks.insert(id.to_string(), Instant::now());
        self.agent_expiry.remove(id);
    }
}
