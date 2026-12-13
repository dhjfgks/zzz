//! 把一个流式回复事件折叠进 `App`。绘制由整帧从历史完成，这里只维护历史
//! 顺序和运行状态；返回值表示流是否刚刚**结束**，事件循环据此执行回合结束
//! 的分发。
//!
//! match 里有两条反复出现的规则：
//!
//! - **交错以收束开头。** 每个非文本项——工具批次、工具开始、agent 组——
//!   先把前面的助手文本收束成独立消息（`App::flush_streaming_segment`），
//!   新项因此在历史里排在那段文本之后。
//! - **通知落在模型读到它的位置。** background 完成项的单元格等到
//!   `StreamEvent::NoticeDelivered`（[`Session::settle_delivered_notice`]）：
//!   它在该轮工具结果之后、下一轮的边界到达。被命令杀掉的 shell 因此紧跟
//!   那条命令的单元格报告；模型正在写调用时到达的注记则排在那条调用之后。
//!   工具边界从不落定注记——那会把它放到从未告知过的调用之前
//!   （docs/tools/background.md）。

use zeroth::app::{App, CONNECTION_LOST_NOTICE, ToastKind, ToolPlacement, ToolStatus, group_kind};
use zeroth::session::RequestUsage;
use zeroth::stream::{StreamEvent, ToolRun};

use super::Session;

/// How soon a live reply delta asks for its next frame. The status line's own
/// animation re-arms at 80 ms; text and a streaming `write` preview read better
/// at ~30 fps, and a fast reply's batches are already coalesced in the loop.
const STREAM_FRAME_INTERVAL: std::time::Duration = std::time::Duration::from_millis(32);

/// One backend tool result. What the model sees and what the cell shows are
/// not always the same string, so both survive until recording.
enum ToolResolution<'a> {
    Finished { output: &'a str, ok: bool },
    Rejected { display: &'a str, result: &'a str },
    Answered { display: &'a str, result: &'a str },
    Backgrounded { output: &'a str },
}

struct ToolSettlement<'a> {
    id: Option<&'a str>,
    truncated: bool,
    run: ToolRun,
    resolution: ToolResolution<'a>,
}

impl ToolSettlement<'_> {
    /// Fold the result into the conversation and report where the recorded
    /// tool belongs, with or without a terminal. A duplicate or stale result
    /// must never move a previously placed tool again.
    fn record(self, app: &mut App) -> Option<ToolPlacement> {
        if self.truncated {
            app.set_tool_truncated_for(self.id);
        }
        app.set_tool_run_for(self.id, self.run);
        match self.resolution {
            ToolResolution::Finished { output, ok } => app.end_tool_for(self.id, output, ok),
            ToolResolution::Rejected { display, result } => {
                app.reject_tool_for(self.id, display, result)
            }
            ToolResolution::Answered { display, result } => {
                app.answer_tool_for(self.id, display, result)
            }
            ToolResolution::Backgrounded { output } => app.background_tool_for(self.id, output),
        }?;
        Some(app.place_resolved_tool())
    }
}

/// 折叠后的一批回复事件是立即绘制，还是等宽松的 32 ms 节拍。带工具参数增量
/// （流式 `write` 预览）的批次与流结束走立即帧下限；普通文本继续合并。
const fn reply_draws_immediately(ended: bool, write_preview: bool) -> bool {
    ended || write_preview
}

impl Session<'_> {
    /// 折叠单个回复事件。`true` 表示流刚刚**结束**（`StreamDone`/`Error`），
    /// 调用方随后要执行回合结束的分发。
    pub(crate) fn on_stream_event(&mut self, event: StreamEvent) -> bool {
        // 标记本次回复尝试的起点。之后的 `Retrying` 会回退到这里
        // （docs/providers/offline.md *A connection lost mid-reply*）。
        self.conversation.app.track_attempt(&event);
        match event {
            StreamEvent::AgentBatch { background, agents } => {
                // 一批子 agent 启动。和工具批次一样先收束前面的文本，再种下
                // 名册和运行中的组单元格；组在解析前一直留在 live 状态
                // （docs/agents/agent-tool.md）。启动不是 read，所以打开的
                // read/search 组先关闭（docs/ui/tool-groups.md）。
                self.close_tool_group();
                self.flush_segment();
                self.conversation.app.start_agent_group(background, &agents);
                // 启动延迟 Ctrl+B 提示的时钟：前台组也能像运行中的命令一样
                // 转到后台（docs/tools/background.md）。
                if !background {
                    self.conversation.clocks.command_start = Some(std::time::Instant::now());
                }
                false
            }
            StreamEvent::AgentGroupDone { background, agents } => {
                // 组结束了：记录它的树状单元格，边界与 ToolEnd 相同。调用方
                // 已经排空 agent 通道，因此每份名册快照都是最终的
                // （docs/agents/agent-tool.md）。启动时已经关过 read/search
                // 组，这里再关一次让记录紧挨着这里（docs/ui/tool-groups.md）。
                self.close_tool_group();
                let _ = self
                    .conversation
                    .app
                    .finish_agent_group(background, &agents);
                self.conversation.clocks.command_start = None;
                false
            }
            StreamEvent::Chunk(chunk) => {
                // 文本只进流式缓冲，绘制帧从那里取预览；完整的历史消息在
                // 收束（flush）时记录。
                self.conversation.app.push_chunk(&chunk);
                // 真正的回复文本会关闭打开的 read/search 组，让组的那一行
                // 排在回复第一行之前。空白不算内容，因此不关闭
                // （docs/ui/tool-groups.md）。
                if self
                    .conversation
                    .app
                    .streaming_text()
                    .is_some_and(|text| !text.trim().is_empty())
                {
                    self.close_tool_group();
                }
                false
            }
            StreamEvent::RoundCalls(calls) => {
                // 轮次身份进入记录（docs/providers/prompt-caching.md）：在该轮
                // 的单元格之前打开，使它们产生的每条记录带上 provider 的 id。
                // 这里不绘制任何内容。
                self.conversation.app.open_round(calls);
                false
            }
            StreamEvent::ToolBatch(items) => {
                // 一批工具调用到达。先收束前面的助手文本，让单元格排在它
                // 之后，再把整批注册为 `Waiting`：所有调用一起出现，
                // 排队的显示 `⎿ Waiting…`。这里不产生历史项——批次保持 live
                // 直到各调用结束；随后的 ToolStart 把队首从 `Waiting` 改成
                // `Running`（docs/tools/parallel-tools.md）。
                self.flush_segment();
                self.conversation.app.start_tool_batch(&items);
                // 批次以非 read 调用开头时，关闭打开的 read/search 组；
                // 以 read 开头则加入它（docs/ui/tool-groups.md）。
                self.close_group_unless_the_front_reads();
                false
            }
            StreamEvent::ToolStart {
                call_id,
                name,
                args,
                arguments,
                ..
            } => {
                // 先收束助手文本，让工具在历史里排在它之后，再把调用显示为
                // 运行中。对批次里的调用缓冲区是空的（ToolBatch 已收束），
                // 这里是 no-op，`start_tool` 把队首的 `Waiting` 提升为运行；
                // 独立调用（dummy 或 shell，没有批次）则压入新的运行项。
                self.flush_segment();
                self.conversation.app.start_tool_for(
                    call_id.as_deref(),
                    &name,
                    &args,
                    arguments.as_deref(),
                );
                // 非 read 调用在运行前关闭打开的 read/search 组，让组的那一行
                // 排在这个单元格之上（docs/ui/tool-groups.md）。
                self.close_group_unless_the_front_reads();
                // Give this command its own clock, which the delayed Ctrl+B
                // hint reads: a quick command never flashes the hint, and a
                // tool starting late in a turn cannot borrow the turn's
                // elapsed time. A second worker in the same batch leaves it
                // alone — the batch's calls began together and share elapsed.
                self.conversation
                    .clocks
                    .command_start
                    .get_or_insert_with(std::time::Instant::now);
                false
            }
            StreamEvent::ToolEnd {
                call_id,
                output,
                ok,
                truncated,
                run,
            } => self.settle_tool_event(ToolSettlement {
                id: call_id.as_deref(),
                truncated,
                run,
                resolution: ToolResolution::Finished {
                    output: &output,
                    ok,
                },
            }),
            StreamEvent::ToolRejected {
                call_id,
                display,
                result,
                truncated,
                run,
            } => self.settle_tool_event(ToolSettlement {
                id: call_id.as_deref(),
                truncated,
                run,
                resolution: ToolResolution::Rejected {
                    display: &display,
                    result: &result,
                },
            }),
            StreamEvent::ToolAnswered {
                call_id,
                display,
                result,
                truncated,
                run,
            } => self.settle_tool_event(ToolSettlement {
                id: call_id.as_deref(),
                truncated,
                run,
                resolution: ToolResolution::Answered {
                    display: &display,
                    result: &result,
                },
            }),
            StreamEvent::ToolBackgrounded {
                id: _,
                call_id,
                output,
                run,
            } => self.settle_tool_event(ToolSettlement {
                id: call_id.as_deref(),
                truncated: false,
                run,
                resolution: ToolResolution::Backgrounded { output: &output },
            }),
            StreamEvent::TaskCall {
                name,
                args,
                arguments,
                output,
                ok,
                tasks,
            } => {
                // 任务工具解析了（docs/tools/task-tools.md）。像 ToolBatch 一样
                // 先收束前面的文本，使每轮叙述成为独立的 `●` 项。记录会追加
                // 隐藏的历史项并安装清单快照；状态行下方的清单是它唯一的
                // 显示，没有单独的单元格。
                self.flush_segment();
                self.conversation
                    .app
                    .record_task_call(&name, &args, &arguments, &output, ok, tasks);
                false
            }
            StreamEvent::ToolOutput { call_id, chunk } => {
                // Running tool output: append it to the live call so the cell
                // tails it (docs/ui/tool-streaming.md). Nothing is committed;
                // the tail stays live until ToolEnd commits the final cell,
                // and the next draw tick repaints the preview with the new
                // text.
                self.conversation
                    .app
                    .push_tool_output_for(call_id.as_deref(), &chunk);
                false
            }
            StreamEvent::ToolScreen {
                call_id,
                settled,
                live,
            } => {
                // Interactive command output: settled lines append while live
                // rows replace the previous ones, so a progress bar redraws
                // in place (docs/tools/interactive-shell.md). Like
                // ToolOutput, this stays live.
                self.conversation
                    .app
                    .push_tool_screen_for(call_id.as_deref(), &settled, &live);
                false
            }
            StreamEvent::ToolTitle { call_id, title } => {
                // The executor refined the header, e.g. a `bash_session`
                // call's session command next to its keys.
                self.conversation
                    .app
                    .set_tool_title_for(call_id.as_deref(), &title);
                false
            }
            StreamEvent::HookNote {
                label,
                text,
                report,
            } => {
                // 生命周期钩子在回合中途追加了会话文本，或报告了要在单元格
                // 里显示的内容（docs/tools/hooks.md *The hook-run cell*）。
                // 先收束助手段落，让后续内容作为独立消息流式输出，再记录
                // 注记——回复下方的 `● Ran 1 Stop hook`。compact 回合的注记
                // （PreCompact 的指令）和它的 chunk 一样是临时的：它们进入了
                // 摘要请求，文本不能留在会话记录里；只有它的单元格进入，
                // 作为 `Context compacted` 上方的钩子轨迹。
                if self.conversation.app.is_compacting() {
                    if report.is_some() {
                        self.commit_hook_note(&label, "", report);
                    }
                } else {
                    self.flush_segment();
                    self.commit_hook_note(&label, &text, report);
                }
                false
            }
            StreamEvent::Steered { text } => {
                // 排队消息在轮次边界进入运行中的回合并被接受
                // （docs/input/queue.md）。模型已经收到它，所以框上方的待发行
                // 变成真正的用户气泡。`deliver_steered` 先收束前面的助手
                // 段落，再记录消息并计入本回合的 `↑`。
                //
                // compact 回合不会走到这里：`App::turn_steerable` 拒绝它们。
                // 气泡同时关闭打开的 read/search 组
                // （docs/ui/tool-groups.md）。
                self.flush_segment();
                self.close_tool_group();
                let _ = self.conversation.app.deliver_steered(&text);
                false
            }
            StreamEvent::NoticeDelivered { seq } => {
                // 轮次边界上回合从牌板取走了一条 background 注记
                // （docs/tools/background.md）。模型在发出的请求里读到它，
                // 位置就在上一轮工具结果之后，所以被暂存的单元格在这里
                // 落定，历史与后续上下文都和线上顺序一致。`Steered` 的
                // 舞步同样适用：先收束助手段落。在轮次顶部这是 no-op
                // （工具解析已经收束过），但 Stop 钩子的续写会开在它自己
                // 流过的回复上。
                //
                // `/compact` 回合不能现在记录：单元格会排在标记之前，并随
                // 其余内容一起消失。它保持暂存到回合结束、标记之后，下一个
                // 上下文仍会带着它（HookNote 规则）。
                if !self.conversation.app.is_compacting() {
                    self.flush_segment();
                    self.settle_delivered_notice(seq);
                }
                false
            }
            StreamEvent::PromptBlocked { reason } => {
                // A UserPromptSubmit hook rejected the prompt before the
                // first request (docs/tools/hooks.md), ending the turn. Tear
                // it down, remove the submission from history, and show the
                // red notice: erased from context, still visible to the user.
                self.halt_for_block(&reason);
                true
            }
            StreamEvent::ToolNote { call_id, note } => {
                // The auto-mode classifier allowed the running call. Attach
                // the provenance note so the resolved cell gains the dim
                // `⎿ Allowed by auto mode classifier` row
                // (docs/state/permissions.md). Nothing commits now; the note
                // travels with the call until its ToolEnd.
                self.conversation
                    .app
                    .set_tool_note_for(call_id.as_deref(), &note);
                false
            }
            StreamEvent::Permission(request) => {
                // 工具需要用户的回答。升起权限提示，暂存 composer 草稿；后端
                // 线程停在 gate 上，直到 `Action::ResolvePermission` 回答
                // （docs/state/permissions.md）。提示是 live 状态，没有调用
                // 开始，所以不记录任何内容。主回合的非 read 调用在解析时
                // 反正会关闭 read/search 组，让组的那一行先落定；被询问的
                // read 保持组打开（docs/ui/tool-groups.md）。
                if request.agent_id.is_none() {
                    self.close_group_unless_the_front_reads();
                }
                self.conversation.app.open_permission(request);
                false
            }
            StreamEvent::AskUser(request) => {
                // The model asked the user something. Raise the modal,
                // stashing the composer draft; the backend thread waits
                // on the ask gate until `Action::ResolveAsk` answers
                // (docs/tools/ask.md). If the user is away, the idle clock
                // started by the next draw expires and resolves it unanswered.
                self.conversation.app.open_ask(request);
                false
            }
            StreamEvent::ThinkingStart => {
                // 新阶段开始：启动它的时钟，让状态行读到 `Thinking for Ns`。
                // 思考内容本身永远只存在于 live 状态。显示打开时，推理缓冲
                // 打开，让条带预览到达的思维链（docs/ui/thinking-stream.md）。
                self.conversation.clocks.thinking_start = Some(std::time::Instant::now());
                // `/settings` 的 **Hide thinking** 每个阶段读一次，会话中途
                // 切换会立刻影响下一阶段（docs/state/settings.md）。
                if self.conversation.app.settings().show_thinking() {
                    // 第一条规则：交错前先收束。live 思考块和工具单元格一样，
                    // 所以前面的助手文本**在这里**收束，成为独立消息——隐藏
                    // 阶段什么都不显示，不能拆分回复（docs/ui/thinking-stream.md）。
                    self.flush_segment();
                    self.conversation.app.begin_reasoning();
                }
                false
            }
            StreamEvent::ThinkingChunk(chunk) => {
                // 推理增量计入 token 统计，并在阶段打开时累积进 live 块。
                // 它不写历史；阶段结束时折叠成的单元格才写。
                self.conversation.app.push_thinking(&chunk);
                false
            }
            StreamEvent::ToolCallDelta(piece) => {
                // 正在生成一个工具调用。像推理一样计入 token 统计，让状态跳动；
                // `write` 会边流式边在 live 单元格里预览文件
                // （docs/ui/write-streaming.md）。调用解析时才写历史。
                //
                // 又是第一条规则：开启预览单元格的那一片意味着前面的文本
                // **此刻**就收束，成为独立消息。
                if self.conversation.app.push_tool_call_fragment(&piece) {
                    self.flush_segment();
                }
                // `write` 不是 read，但 scratchpad 写入属于组
                // （docs/ui/tool-groups.md *Scratchpad edits*）。只有目标路径
                // 表明写到别处时，才在写入单元格之前关闭组。
                if self.conversation.app.draft_ends_group() {
                    self.close_tool_group();
                }
                false
            }
            StreamEvent::ThinkingEnd => {
                // 阶段结束：把 live 块折叠成 `Thought for … · … tokens`
                // 单元格。现在落定——在该轮回复或工具调用存在之前——才能让它
                // 在历史和绘制里排在前头（docs/ui/thinking-stream.md）。
                self.settle_reasoning();
                false
            }
            StreamEvent::StreamDone => self.finish_stream(),
            StreamEvent::Retrying { attempt, max } => {
                // 请求失败，正在重试：可能在任何内容之前，也可能在连接中途
                // 断开之后。失败的那次尝试作废（docs/providers/offline.md
                // *A connection lost mid-reply*）：它流过的文本在下次尝试的
                // 第一个字节前撤回，打开的阶段直接丢弃而不落定（时钟停止），
                // 它记录的任何项都从历史撤销。随后状态行显示重试。
                let withdrawn = self.conversation.app.withdraw_attempt();
                self.conversation.clocks.thinking_start = None;
                self.conversation.app.set_retry(attempt, max);
                // 只在它可见的地方说明丢失。agent 会话视图下主回复不在屏上，
                // toast 会错误地归咎于该 agent（`tui::agent` 报告自己的丢失）。
                // 撤回会推进历史 generation，下一帧整帧重建时文本自然消失。
                if withdrawn.anything() && self.conversation.app.overlays.agent_view.is_none() {
                    self.toast(CONNECTION_LOST_NOTICE, ToastKind::Info);
                }
                false
            }
            StreamEvent::Offline { host, attempts } => {
                // The backend could not connect and is retrying every few
                // seconds until it can (docs/providers/offline.md). This is
                // live state only: the status line shows `Waiting for
                // internet…` above the host row, timed by the turn clock the
                // draw tick already injects. Nothing commits, and the next
                // content clears it.
                self.conversation.app.set_offline(&host, attempts);
                false
            }
            StreamEvent::Usage(usage) => {
                // The provider's real usage for the round: replace the
                // app-side estimate with its accounting, cache detail
                // included (docs/providers/prompt-caching.md). The live tally
                // is not committed — StreamDone commits the turn total — but
                // the request's `usage` line is recorded where it finished,
                // among the items recorded so far
                // (docs/state/rollout-records.md).
                self.conversation.app.apply_usage(&usage);
                self.conversation.recorder.record_usage(RequestUsage {
                    after: self.conversation.app.conversation.history.len(),
                    usage,
                    agent: None,
                    // A summarization request marks itself: it belongs to
                    // no turn's `summary`, because its marker lands only at
                    // StreamDone and the turn is still compacting here.
                    compact: self.conversation.app.is_compacting(),
                });
                false
            }
            StreamEvent::Error(message) => {
                // 后端死亡时打开的阶段保留它流过的内容。先落定它，让单元格
                // 排在部分回复和红色通知之前（docs/ui/thinking-stream.md）。
                self.settle_reasoning();
                // read/search 组随后带着它持有的全部内容关闭
                // （docs/ui/tool-groups.md）。
                self.close_tool_group();
                // 失败也会带走运行中的前台 agent 组：
                // `App::resolve_live_agent_group` 中断每个成员，其中一个可能
                // 正是屏上的会话。该落定不产生自己的事件，所以这里先做
                // 会话视图的预折叠工作（docs/agents/agent-view-streaming.md）。
                self.begin_turn_agent_settle();
                // 现在就读取命令时钟：headless 运行没有会注入它的绘制帧
                // （docs/state/rollout-records.md）。
                self.conversation.app.set_command_elapsed(
                    self.conversation
                        .clocks
                        .command_start
                        .map(|start| start.elapsed()),
                );
                let failed = self.conversation.app.fail_stream(&message);
                let failed_turn = failed.is_some();
                if let Some(failure) = failed {
                    // 在用户处理它之前，herdr 面板把该回合显示为需要注意，
                    // 而不是已完成（docs/architecture/herdr.md）。
                    self.herdr_turn_failed(&failure.error);
                    // 运行中的组随回合死亡，但它的子 agent 线程只有在这里
                    // 杀掉才会结束——持有等待循环的后端线程已经不在了。
                    // 对后端已经解析的 agent 是幂等的
                    // （docs/agents/agent-tool.md）。
                    if let Some(group) = &failure.agents {
                        for entry in &group.agents {
                            let _ = self.conversation.agent_registry.kill(&entry.id);
                        }
                    }
                }
                self.conversation.clocks.end_turn();
                // 失败落定同样是一记边缘事件，值得一声铃（kitty 未聚焦
                // 时亮 🔔）；空闲时 fail_stream 返回 None，这次不响。
                if failed_turn {
                    self.screen.bell();
                }
                true
            }
        }
    }

    /// 展示回复 reducer 已经应用的记录。工具事件永远不会结束它所在的回合。
    fn settle_tool_event(&mut self, settlement: ToolSettlement<'_>) -> bool {
        let _ = settlement.record(&mut self.conversation.app);
        self.conversation.stop_command_clock_if_idle();
        false
    }

    /// `StreamDone` 分支。`/compact` 回合安静结束；否则这里是最终回复、暂存的
    /// 完成项和 `Done for Ns` 回执，顺序保证迟到的完成通知落在回执**上方**。
    fn finish_stream(&mut self) -> bool {
        // 结束回合会关闭任何打开的 read/search 组
        // （docs/ui/tool-groups.md）。
        self.close_tool_group();
        // /compact 回合的结束（docs/architecture/compact.md）。标记在这里
        // 追加；没有任何内容进入会话，所以没有最终文本，也没有 Done-for-Ns
        // 回执，`● Context compacted` 单元格就是记录。dispatch_after_turn
        // 随后像每个回合结束一样快照并排空队列，compress 期间排队的批次
        // 因此建立在压缩后的上下文上。回合的实际耗时写进标记，让单元格
        // 显示压缩花了多久。
        if self
            .conversation
            .app
            .finish_compact(
                self.conversation
                    .clocks
                    .turn_start
                    .map_or(0, |start| start.elapsed().as_secs()),
            )
            .is_some()
        {
            self.settle_bg_completions();
            self.conversation.clocks.end_turn();
            return true;
        }
        // 记录最终回复，然后清除状态并**构建**回执但暂不记录：一个没有被
        // 任何 agent 读取的 background 完成项——最终文本流式期间结束的
        // shell——必须落在 `Done for Ns` 上方（顺序：收束回复，落定暂存的
        // 完成项，最后记录回执）。通常没有待处理项，`settle_bg_completions`
        // 是 no-op（docs/tools/background.md）。
        let _ = self.conversation.app.finish_stream();
        let elapsed = self
            .conversation
            .clocks
            .turn_start
            .map_or(0, |start| start.elapsed().as_secs());
        let turn_summary = self.conversation.app.take_turn_summary(elapsed);
        // 先于回执记录落定，通知因此总在回执上方。
        self.settle_bg_completions();
        if let Some(summary) = turn_summary {
            self.commit_turn_summary(summary);
        }
        self.conversation.clocks.end_turn();
        // 回合正常落定：向终端发一记 BEL。持续输出时它不响，只有收尾
        // 这一个边沿响。聚焦时由终端按其铃铛设置呈现、未聚焦时 kitty
        // 亮 `bell_on_tab` 标记；上方 `/compact` 路径安静返回，不响。
        self.screen.bell();
        true
    }
    /// 结束打开的思考阶段：停止时钟，把该阶段记录成
    /// [`zeroth_model::types::Reasoning`] 项。阶段结束的三条路径——自己的
    /// `ThinkingEnd`、Esc 中断、后端错误——共用这一个落定助手；后两者先运行
    /// 它，记录的任何内容都排在它产生的部分回复之前。
    ///
    /// 没有打开的阶段（显示关闭，或没产生文本）时什么都不做，调用方无需
    /// 自行判断。
    ///
    /// **交错前先收束：** 模型可能在开始回答之后才推理，所以阶段之前的助手
    /// 文本先收束成独立消息（`App::flush_streaming_segment`，与 ToolStart
    /// 相同），否则思考项会插进正在流式的段落中间
    /// （docs/ui/thinking-stream.md）。
    pub(crate) fn settle_reasoning(&mut self) {
        let thinking_secs = self
            .conversation
            .clocks
            .thinking_start
            .map_or(0, |start| start.elapsed().as_secs());
        self.conversation.clocks.thinking_start = None;
        // 什么都没想：没有打开的阶段（显示关闭），或阶段没产生文本。丢弃它，
        // 不拆分回复——收束会为一个永远不会记录的单元格拆开段落。
        if self
            .conversation
            .app
            .reasoning()
            .is_none_or(|text| text.trim().is_empty())
        {
            self.conversation.app.finish_reasoning(thinking_secs);
            return;
        }
        // 阶段之前的文本成为独立的历史消息，思考项因此排在它之后。通常
        // 已经收束过（`ThinkingStart` 在 live 块出现时收束），这里覆盖
        // Esc/错误在阶段中途落定、以及 live 块从未出现的情况。
        self.flush_segment();
        let _ = self.conversation.app.finish_reasoning(thinking_secs);
    }

    /// 收束交错单元格之前的助手文本：先关闭打开的 read/search 组，再把
    /// 流式缓冲记录成独立消息。空缓冲是 no-op（批次事件已经收束过）。
    fn flush_segment(&mut self) {
        // 文本不可能属于打开的 read/search 组，所以先关闭组，再记录文本
        // （docs/ui/tool-groups.md）。
        if self
            .conversation
            .app
            .streaming_text()
            .is_some_and(|text| !text.trim().is_empty())
        {
            self.close_tool_group();
        }
        let _ = self.conversation.app.flush_streaming_segment();
    }
}

impl Session<'_> {
    /// 关闭打开的 read/search 组——除非 live 队列的队首是即将加入它的
    /// read、search 或列目录调用（docs/ui/tool-groups.md）。批次公告、调用
    /// 开始和主回合的权限提示都会问这个问题。空队列会关闭组，因为接下来
    /// 的内容不可能是 read。
    fn close_group_unless_the_front_reads(&mut self) {
        let front_joins = self
            .conversation
            .app
            .tool_queue()
            .front()
            .is_some_and(|call| group_kind(call, self.conversation.app.path_display()).is_some());
        if !front_joins {
            self.close_tool_group();
        }
    }

    /// The reply-channel branch: fold one event while keeping its subagent
    /// bookkeeping in step, then run the turn-end dispatch if the stream
    /// ended.
    ///
    /// Draining the subagent channel first is what makes a group resolution
    /// correct: each member's terminal event was queued there *before* the
    /// backend sent the resolution, so draining first leaves the roster
    /// snapshots final when group entries are recorded
    /// (`docs/agents/agent-tool.md`).
    pub(crate) fn on_reply_event(&mut self, event: StreamEvent) {
        let ended = self.on_reply_event_inner(event);
        self.schedule_after_reply(ended, false);
    }

    /// Fold a **batch** of reply events drained from the channel, then ask for
    /// one frame. A fast model can make the channel run ahead of the loop; one
    /// event per `select!` arm paid the per-event frame request and loop-bottom
    /// bookkeeping for every delta. The batch keeps the same order and the same
    /// end-of-stream dispatch, and schedules a single frame at the end.
    pub(crate) fn on_reply_batch(&mut self, events: impl Iterator<Item = StreamEvent>) {
        let mut ended = false;
        let mut write_preview = false;
        for event in events {
            // 一片 `write` 参数增量会让预览单元格长大。纯文本批次晚 32 ms 看不出
            // 问题，但快速模型的文件正文到了却晚一拍才上屏，正是「write 跟不上」
            // 的卡顿：这类批次走立即帧下限（`docs/ui/write-streaming.md`）。
            write_preview |= matches!(&event, StreamEvent::ToolCallDelta(_));
            ended |= self.on_reply_event_inner(event);
        }
        self.schedule_after_reply(ended, write_preview);
    }

    /// 单个事件或一批事件之后的帧请求。普通文本合并到状态的约 30 fps 节拍，
    /// 不为每片各画一帧：否则模型每秒流 50 片就会为同一段文本画 50 帧。带流式
    /// 工具参数（即 `write` 预览）的批次按 120 fps 下限请求下一帧，让单元格跟住
    /// 模型，而不是落后至多 32 ms。按键仍可经调度器的紧急路径把待绘制帧提前，
    /// 回合的最后一个事件则总是立即绘制。
    fn schedule_after_reply(&self, ended: bool, write_preview: bool) {
        if reply_draws_immediately(ended, write_preview) {
            self.frame.schedule_frame();
        } else {
            self.frame.schedule_frame_in(STREAM_FRAME_INTERVAL);
        }
    }

    fn on_reply_event_inner(&mut self, event: StreamEvent) -> bool {
        // For a launched agent group, start each member's runtime clock. The
        // boundary owns these clocks (docs/agents/agent-tool.md).
        if let StreamEvent::AgentBatch { agents, .. } = &event {
            for spec in agents {
                self.conversation
                    .agent_clocks
                    .insert(spec.id.clone(), std::time::Instant::now());
            }
        }
        let linger_ids: Option<Vec<String>> =
            if let StreamEvent::AgentGroupDone { agents, background } = &event {
                (!background).then(|| agents.iter().map(|a| a.id.clone()).collect())
            } else {
                None
            };
        if matches!(&event, StreamEvent::AgentGroupDone { .. }) {
            self.drain_agent_events();
        }
        let ended = self.on_stream_event(event);
        // Foreground members have now settled, so arm their linger sweeps; a
        // background group's members keep running.
        if let Some(ids) = linger_ids {
            self.conversation.settle_group_members(ids);
        }
        if ended {
            // The stream ended. Settle every background completion still held
            // — most settled earlier where an agent read the note; this
            // catches those no round took — then send the next queued batch as
            // the following turn. Enter messages batch into one turn; each
            // Tab-opened follow-up flushes at its own turn end, so they run in
            // order. With nothing queued, a model-launched completion whose
            // note the agent never took from the board dispatches the
            // automatic follow-up turn instead (docs/tools/background.md).
            // This also runs under the Ctrl+O overlay: the queue drains at
            // turn end whatever its Ctrl+T view shows, and the transcript
            // follows. Dispatching records history and *queues* the user
            // bubbles, because `term` never flushes pending lines into the
            // alternate screen; the return draw flushes them, preserving
            // invariant 4.
            self.dispatch_after_turn();
        }
        ended
    }
}

impl Session<'_> {
    /// `UserPromptSubmit` 钩子拦下了提示（docs/tools/hooks.md）。用
    /// [`zeroth::app::App::block_prompt`] 回滚这次提交：消息离开历史、回到
    /// composer，红色通知只记录原因。历史 generation 随之推进，下一帧整帧
    /// 重建时回显的 `❯` 消息自然消失；循环底部的 `recorder.sync` 看到缩短的
    /// 历史，重写 rollout 时不再包含它。调用方的事件分支返回 `true`，因此
    /// `dispatch_after_turn` 仍会快照并排空队列。
    fn halt_for_block(&mut self, reason: &str) {
        self.conversation.app.block_prompt(reason);
        self.conversation.clocks.command_start = None;
    }
}

impl super::conversation::Conversation {
    /// 没有调用仍处于 `Running` 时停止逐命令时钟。批次里其他单元格在某个
    /// 调用解析后仍让它继续计数，延迟的 Ctrl+B 提示继续等待批次自己的耗时。
    fn stop_command_clock_if_idle(&mut self) {
        if !self
            .app
            .tool_queue()
            .iter()
            .any(|tool| tool.status == ToolStatus::Running)
        {
            self.clocks.command_start = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zeroth::app::HistoryItem;

    #[test]
    fn write_preview_and_stream_end_draw_now_other_deltas_coalesce() {
        // 「write 跟不上」那个回归：带流式工具参数的批次过去和纯文本一样等
        // 32 ms，于是快速模型的文件正文总比单元格慢一拍。现在它走立即帧下限，
        // 纯文本仍按约 30 fps 合并。
        assert!(
            reply_draws_immediately(false, true),
            "write preview draws now"
        );
        assert!(reply_draws_immediately(true, false), "last event draws now");
        assert!(reply_draws_immediately(true, true));
        assert!(!reply_draws_immediately(false, false), "text coalesces");
    }

    #[test]
    fn tool_results_record_without_a_terminal_and_keep_model_output() {
        let cases = [
            (
                ToolResolution::Finished {
                    output: "output",
                    ok: true,
                },
                ToolStatus::Ok,
                "output",
                "output",
            ),
            (
                ToolResolution::Finished {
                    output: "error",
                    ok: false,
                },
                ToolStatus::Failed,
                "error",
                "error",
            ),
            (
                ToolResolution::Rejected {
                    display: "not approved",
                    result: "stop and wait",
                },
                ToolStatus::Failed,
                "not approved",
                "stop and wait",
            ),
            (
                ToolResolution::Answered {
                    display: "user answered",
                    result: r#"{"answer":"yes"}"#,
                },
                ToolStatus::Ok,
                "user answered",
                r#"{"answer":"yes"}"#,
            ),
            (
                ToolResolution::Backgrounded {
                    output: "started in the background",
                },
                ToolStatus::Backgrounded,
                "started in the background",
                "started in the background",
            ),
        ];
        for (resolution, status, display, model_output) in cases {
            let mut app = App::new();
            app.start_tool_for(Some("selected"), "bash", "example", None);
            app.start_tool_for(Some("sibling"), "bash", "other", None);
            let run = ToolRun {
                duration_ms: Some(42),
                ..ToolRun::default()
            };
            let placement = ToolSettlement {
                id: Some("selected"),
                truncated: true,
                run,
                resolution,
            }
            .record(&mut app);
            assert_eq!(placement, Some(ToolPlacement::Commit { closed: None }));
            assert_eq!(app.tool_queue().len(), 1);
            assert_eq!(app.tool_queue()[0].args, "other");
            let Some(HistoryItem::Tool(tool)) = app.conversation.history.last() else {
                panic!("tool settlement was not recorded");
            };
            assert_eq!(tool.status, status);
            assert_eq!(tool.output, display);
            assert_eq!(tool.context_text(), model_output);
            assert_eq!(tool.run, run);
            assert!(tool.truncated);
        }
    }

    #[test]
    fn stale_result_does_not_place_history_and_read_group_still_closes() {
        let mut app = App::new();
        let finish = |app: &mut App, id| {
            ToolSettlement {
                id: Some(id),
                truncated: false,
                run: ToolRun::default(),
                resolution: ToolResolution::Finished {
                    output: "output",
                    ok: true,
                },
            }
            .record(app)
        };

        app.start_tool_for(Some("read"), "Read", "README.md", None);
        assert_eq!(finish(&mut app, "read"), Some(ToolPlacement::Held));
        assert_eq!(finish(&mut app, "read"), None);
        assert_eq!(app.conversation.history.len(), 1);
        assert_eq!(app.tool_group_range(), Some(0..1));

        app.start_tool_for(Some("write"), "Write", "notes.md", None);
        assert_eq!(
            finish(&mut app, "write"),
            Some(ToolPlacement::Commit { closed: Some(0..1) })
        );
        assert_eq!(app.conversation.history.len(), 2);
        assert!(app.tool_group_range().is_none());
    }
}
