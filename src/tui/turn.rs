//! 开始与结束回合。
//!
//! 每个回合的开始都汇入本模块，它们做同样的四件事：记录起因、重置逐回合
//! 时钟、派生上下文、在上下文上生成后端。五种起因：
//!
//! - [`Session::start_turn`] — 用户的消息（可能是一批）。`Submit` 是单条批次；
//!   队列冲刷把一批作为同一个回合发送（docs/input/queue.md）。
//! - [`Session::run_shell`] — `!command`，本地运行但走同一条回复通道，状态条、
//!   Esc 中断和整帧重绘因此无需特例（docs/input/shell-command.md）。
//! - [`Session::start_background_turn`] — 告诉模型后台 shell 或 agent 已完成的
//!   自动后续回合（docs/tools/background.md）。
//! - [`Session::start_compact_turn`] — 摘要回合，回复被转入 compact 缓冲而不进
//!   会话记录（docs/architecture/compact.md）。
//! - [`Session::submit_startup_prompt`] — 命令行上的 `[PROMPT]`，在 bootstrap
//!   时像 Enter 一样提交（docs/cli/cli.md）。
//!
//! 回合结束也只有一个函数：[`Session::dispatch_after_turn`]，在**每个**回合结束
//! 点运行（`StreamDone`、后端错误、两种 Esc 中断结果、空闲完成到达），这些
//! 路径因此不会漂移。它快照代码状态、落定暂存的通知，再分发接下来的内容——
//! 排队的批次，或关于模型从未听说过的完成的后续回合。
//!
//! 停止回合是 [`super::conversation::Conversation::abandon_inflight`]，那里唯一的
//! 规则是**绝不在循环上 `join()`**：真实后端可能停在阻塞读取里长达一个
//! op-timeout，join 会把整个 UI 冻结那么久（docs/input/interrupt.md）。

use std::path::PathBuf;
use std::time::Instant;

use zeroth::app::{App, QueuedTurn};
use zeroth::background::PendingNotice;
use zeroth::checkpoint;
use zeroth::context;
use zeroth::paste;
use zeroth::project_doc;
use zeroth::stream::{CancelToken, ReplySource};

use super::Session;
use super::conversation::Conversation;
use super::shell::spawn_shell_command;

/// One turn's user input handed to [`Session::start_turn`]: the text message(s)
/// — a Submit is a batch of one, a queue flush a batch — plus any Ctrl+V-attached
/// images as their `(placeholder, path)` pairs (`UserMessage`'s `text` +
/// `local_images`): the names let recording match each path to the message whose
/// text carries its placeholder. See `docs/input/image-paste.md`.
pub(crate) struct TurnInput {
    pub(crate) texts: Vec<String>,
    pub(crate) images: Vec<(String, PathBuf)>,
}

/// 一次已记录的提交。运行时使用提示与附件路径；历史项本身已经写入
/// `App`，整帧绘制从那里读取。
struct RecordedUserTurn {
    prompt: String,
    paths: Vec<PathBuf>,
}

fn record_user_turn(app: &mut App, input: TurnInput) -> RecordedUserTurn {
    let TurnInput { texts, images } = input;
    let paths = images.iter().map(|(_, path)| path.clone()).collect();
    // 同一个占位符可能出现在多条排队消息里。
    let attachments = paste::distribute_images(&texts, images);
    for (text, attachments) in texts.iter().zip(attachments) {
        app.record_user_message_with_images(text, attachments);
    }
    RecordedUserTurn {
        prompt: texts.join("\n"),
        paths,
    }
}

/// A turn-end snapshot that finished on its own thread
/// (`docs/state/checkpoint.md`): the history length it was taken at, the
/// rewind epoch it belongs to, and the store's commit when git succeeded.
pub(crate) struct CheckpointDone {
    pub(crate) after: usize,
    pub(crate) epoch: u64,
    /// The session-start snapshot (`after == 0`) has no pending turn to
    /// dispatch; it only records its base commit.
    pub(crate) session_start: bool,
    pub(crate) commit: Option<String>,
}

/// A checkpoint **restore** that finished on its own thread — the code reset a
/// backtrack or a `/resume` performs (`docs/state/checkpoint.md`). `token` is the
/// restore's identity: a later rewind bumps [`Session::restore_token`], so a
/// result that lands after another restore started is dropped rather than
/// reporting a tree state it no longer describes.
pub(crate) struct RestoreDone {
    pub(crate) token: u64,
    pub(crate) restored: bool,
    pub(crate) backup_succeeded: bool,
    /// The confirmation to toast on success — the caller's own wording
    /// ("checkpoint restored" for a `/resume`, "code rewound" for a backtrack),
    /// carried across the thread so the two paths keep their own copy.
    pub(crate) notice: &'static str,
}

/// The restore in flight. New turns wait in the input queue until the worker
/// finishes, so its reset cannot overwrite a later turn's edits.
pub(crate) struct PendingRestore {
    pub(crate) token: u64,
    pub(crate) began: Instant,
    /// The worker running `snapshot` + `git reset`/`clean`. Joined before the
    /// next restore starts, so two git processes never hold the store's index at
    /// once.
    pub(crate) handle: std::thread::JoinHandle<()>,
}

/// The snapshot in flight, with the turn-end dispatch it deferred. A queued
/// follow-up (or the automatic completion turn) must not start editing before
/// the just-ended state is captured; it waits for this result instead of
/// blocking the loop.
pub(crate) struct PendingCheckpoint {
    after: usize,
    epoch: u64,
    began: Instant,
    /// The worker running `git`. Joined on a rewind: the restore must not run
    /// against the store while the snapshot still holds its index lock.
    handle: std::thread::JoinHandle<()>,
    /// The unheard completion notices collected for the deferred dispatch.
    /// `None` until `dispatch_after_turn` has finished its non-checkpoint
    /// work.
    dispatch: Option<Vec<PendingNotice>>,
}

impl Session<'_> {
    /// 为 `input` 的文本启动一个回合：记录每条用户消息，打开流，重置逐回合
    /// 时钟，并在合并后的提示上生成后端。`Submit` 键分支和每次队列冲刷共用
    /// 它，因此两条路径不会漂移。空批次由调用方跳过。
    /// 见 docs/input/queue.md。
    pub(crate) fn start_turn(&mut self, input: TurnInput) {
        // 空屏壁纸是 welcome 的一次性图片：第一回合开始后丢掉编码缓存，
        // 把空闲内存还给会话（docs/ui/redesign.md 的性能红线）。
        let first_turn = self.conversation.app.conversation.history.is_empty()
            && !self.conversation.app.turn_active();
        let Some(recorded) = self.conversation.record_or_queue_user_turn(input) else {
            return;
        };
        if first_turn {
            self.screen.invalidate_images();
        }
        self.conversation.prepare_user_turn(&recorded);

        // These host callbacks still report through the Session. Refresh them
        // before the runtime derives the model request.
        self.rescan_skills_and_agents();
        self.update_day_check();
        self.conversation.launch_user_turn(recorded);
    }

    /// The `[PROMPT]` CLI shortcut (`docs/cli/cli.md`): the message given on the
    /// command line, submitted as the session's first turn the way the
    /// `Submit` key arm submits a draft — a stored secret's value redacted to
    /// its placeholder as a draft's is (`docs/state/secrets.md`), recorded into the
    /// ↑ input history (it *was* submitted), then [`Session::start_turn`] on a
    /// batch of one with no attachments. Called once by `bootstrap`, after the
    /// session directive is applied and the first frame is scheduled, so a
    /// `--continue`/`--resume` load's transcript sits above the new bubble
    /// and the turn appends to the adopted rollout file.
    pub(crate) fn submit_startup_prompt(&mut self, prompt: String) {
        let prompt = self.conversation.app.redact_typed(prompt);
        self.toast_masked_secrets();
        // A headless run's prompt is a script's, not something the user
        // typed: ↑ in the TUI never walks through it (docs/cli/headless.md).
        if !self.screen.is_headless() {
            self.conversation.app.composer.input_history.record(&prompt);
        }
        self.start_turn(TurnInput {
            texts: vec![prompt],
            images: Vec::new(),
        });
    }

    /// 把 `!command` 作为本地回合运行（`Action::RunShell` 分支；见
    /// docs/input/shell-command.md）。`App::begin_shell` 记录 `❯ !command`
    /// 表头（`Role::Shell`）并把命令装成运行中的工具，然后在同一个流式回复
    /// 通道上生成 runner——现有的 `ToolEnd`/`StreamDone` 分支记录单元格，
    /// 且**没有** `Ran for Ns` 回执（`App::end_turn` 对 shell 回合有意返回
    /// `None`——单元格就是记录），Esc 走普通中断路径。
    pub(crate) fn run_shell(&mut self, command: String) {
        // 同 `start_turn`：`!` 命令也是回合，不能在回合结束快照仍在读取工作树
        // 时运行。
        if self.conversation.checkpoint_pending() {
            self.conversation.app.queue_shell_command(command);
            return;
        }
        // begin_shell 把单元格的 `! command` 表头写进历史；整帧绘制从那里
        // 渲染，不需要额外记录（docs/input/shell-command.md）。
        self.conversation.app.begin_shell(&command);
        self.conversation.clocks.start_turn();
        // `!` shell 运行**就是**命令（没有单独的 ToolStart），所以在这里启动
        // 它的 Ctrl+B 提示时钟——快速 `!` 命令永远不会闪现提示。
        self.conversation.clocks.command_start = Some(Instant::now());
        let cancel = CancelToken::new();
        let handle = spawn_shell_command(
            command,
            self.conversation.tx.clone(),
            cancel.clone(),
            self.conversation.registry.clone(),
        );
        self.conversation.inflight = Some((cancel, handle));
    }

    /// 为模型还没听说的 background 完成启动自动后续回合：像
    /// [`Session::start_turn`] 但**没有新的用户消息**——刚落定的注记就是本回合
    /// 的起因，已经在历史里，派生上下文会带着它们（提示文本用它们的上下文
    /// 形式，供空上下文回退/dummy 使用）。模型随后报告结果。
    /// 见 docs/tools/background.md。
    fn start_background_turn(&mut self, notices: &[PendingNotice]) {
        // 循环发起的回合：提示由注记牌板合成，所以 UserPromptSubmit 钩子不能
        // 为它触发（docs/tools/hooks.md）。
        self.conversation.models.mark_synthetic_turn();
        self.conversation.app.begin_stream();
        let prompt = notices
            .iter()
            .map(|note| note.context.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        self.conversation.app.count_user_input(&prompt);
        // 关于 background 完成的后续回合——文本，尚无命令。
        self.conversation.clocks.start_turn();
        // The agent that just finished in the background may have written a
        // skill; this turn is a real model turn, so it re-walks like any other
        // (docs/tools/skills.md).
        self.rescan_skills_and_agents();
        let context = context::context_messages_full(
            self.conversation.app.user_instructions.as_deref(),
            self.conversation.app.memory.as_deref(),
            self.conversation.app.listings.as_deref(),
            &self.conversation.app.conversation.history,
        );
        self.conversation.spawn_reply(prompt, Vec::new(), context);
    }

    /// Start a `/compact` summarization turn (`docs/architecture/compact.md`) — manual
    /// (`Action::Compact`) or auto-triggered (the loop bottom's
    /// `should_auto_compact`). Like [`Session::start_background_turn`], no user
    /// message is recorded: the context is derived as-is and
    /// summarization prompt rides as its final user entry (the real backend
    /// ignores the bare `prompt` whenever the context is non-empty; the prompt
    /// argument still serves the dummy, which scripts a text-only canned summary
    /// for it). Spawns on the **tools-free** one-off backend when one resolved,
    /// else the session backend.
    pub(crate) fn start_compact_turn(&mut self, auto: bool) {
        let compact_backend = self.conversation.models.compact_backend(
            self.conversation.app.thinking.as_ref().and_then(|t| t.mode),
            auto,
        );
        self.conversation.app.begin_compact(auto);
        self.conversation
            .app
            .count_user_input(context::SUMMARIZATION_PROMPT);
        self.conversation.clocks.start_turn();
        let cancel = CancelToken::new();
        // The summarizer reads the same window the model does — the AGENTS.md
        // instructions in front (compact request keeps its initial
        // context too). See docs/state/project-doc.md.
        // …but **not** the skill listing: the summarizer runs on the
        // tools-free backend, so naming a `skill` tool it was never given is
        // the very inconsistency the listing's gate exists to prevent — and
        // the handoff summary has no use for the roster either
        // (`docs/tools/skills.md`).
        let mut compact_context = context::context_messages_full(
            self.conversation.app.user_instructions.as_deref(),
            self.conversation.app.memory.as_deref(),
            None,
            &self.conversation.app.conversation.history,
        );
        compact_context.push(context::ContextMessage::new(
            context::ContextRole::User,
            context::SUMMARIZATION_PROMPT,
        ));
        let spawn_on: &dyn ReplySource = match compact_backend.as_ref() {
            Some(one_off) => one_off,
            None => self.conversation.models.backend(),
        };
        let handle = spawn_on.spawn(
            context::SUMMARIZATION_PROMPT.to_string(),
            Vec::new(),
            compact_context,
            self.conversation.tx.clone(),
            cancel.clone(),
        );
        self.conversation.inflight = Some((cancel, handle));
    }

    /// The every-turn-end dispatch (`docs/tools/background.md`, `docs/input/queue.md`):
    /// snapshot the code state, settle held background completions, then send the
    /// next queued entry — or, with nothing queued and a model-launched
    /// completion **the in-flight agent never heard about** (its note still on
    /// the registry's board — an agent that read it mid-turn owes no follow-up),
    /// start the **automatic follow-up turn** that tells the model its command
    /// finished (the notices are already in history, so they ride the derived
    /// context either way — a queued user batch simply carries them along with no
    /// extra request).
    ///
    /// Shared by every turn-end site (`StreamDone`, a backend error, both
    /// Esc-interrupt outcomes) *and* the idle completion arrival, so the paths
    /// can never drift.
    pub(crate) fn dispatch_after_turn(&mut self) {
        // A background completion can reach the idle session during restore.
        // Leave its notices on the board until the tree has stopped moving.
        if self.conversation.restore_pending.is_some() {
            return;
        }
        let _timing = super::timing::TimingGuard::new("turn-end");
        // 每个回合结束都在结束处关闭打开的 read/search 组
        // （docs/ui/tool-groups.md）；这是兜底，任何关闭点漏掉的组都不会把
        // 它的读取挡在历史之外。
        self.close_tool_group();
        // 首轮对话完成后在后台静默生成会话主题标题并追加到 rollout 文件末尾。
        if !self.conversation.title_requested
            && let Some(path) = self
                .conversation
                .recorder
                .active_path()
                .map(std::path::Path::to_path_buf)
            && let Some((user_text, assistant_text)) =
                zeroth::session::first_turn_texts(&self.conversation.app.conversation.history)
            && !assistant_text.is_empty()
            && let Some(cfg) = self.conversation.models.title_model_config()
        {
            self.conversation.title_requested = true;
            super::workers::spawn_session_title(
                cfg,
                path,
                user_text,
                assistant_text,
                self.conversation.worker_tx.clone(),
            );
        }
        // The turn just ended and its history is settled. The snapshot runs
        // on its own thread; when it lands, the queued follow-up (or the
        // automatic completion turn) is dispatched — so nothing starts
        // editing before the just-ended state is captured, and the loop never
        // waits on `git` (docs/state/checkpoint.md).
        let snapshotting = self.conversation.start_checkpoint_snapshot();
        let (git_branch, git_dirty) = super::host::git_status(&self.conversation.work_dir.path());
        self.conversation.app.set_git_status(git_branch, git_dirty);
        self.settle_bg_completions();
        // A plan whose every task is completed retires here — the turn that
        // finished it showed the all-green rows, and from now on the list is
        // gone rather than hidden, so the model's next `taskcreate` starts a
        // genuinely new plan instead of appending to the old ticks. The
        // shared registry follows, so its next `tasklist` agrees with the
        // strip (docs/tools/task-tools.md).
        if self.conversation.app.retire_finished_tasks() {
            self.conversation.sync_task_registry();
        }
        let unheard = self.conversation.registry.take_pending_notices();
        // A message the turn never reached a round boundary to read — it
        // simply answered — becomes the next turn instead of being dropped
        // (docs/input/queue.md). Taken from the shared handle first so the backend
        // can't read it after the fact, then off the strip and onto the front
        // of the follow-up queue, which `flush_next_queued` dispatches below.
        let _ = self.conversation.steer.take();
        self.conversation.app.reclaim_steered();
        // The finished turn's handle is spent; whatever dispatches below takes
        // its place (and nothing dispatching leaves the loop idle).
        self.conversation.inflight = None;
        if snapshotting {
            if let Some(pending) = self.conversation.checkpoint_pending.as_mut() {
                pending.dispatch = Some(unheard);
            }
            return;
        }
        self.dispatch_after_checkpoint(unheard);
    }

    /// Dispatch whatever comes after the turn-end snapshot: the next queued
    /// turn, else the automatic follow-up about a completion the model never
    /// heard. Shared by the synchronous and deferred paths so they cannot
    /// drift.
    pub(crate) fn dispatch_after_checkpoint(&mut self, unheard: Vec<PendingNotice>) {
        if self.conversation.checkpoint_pending() {
            return;
        }
        if !self.flush_next_queued() && unheard.iter().any(|note| note.from_model) {
            self.start_background_turn(&unheard);
        } else if self.conversation.inflight.is_none() {
            self.dispatch_loop_or_goal_after_turn();
        }
    }

    /// Flush the next queued turn, if any, dispatching by its kind: a text batch
    /// goes to the model ([`Session::start_turn`]) and a `!` command runs locally
    /// ([`Session::run_shell`]) — action-tagged drain
    /// (`maybe_send_next_queued_input`). Returns whether anything dispatched.
    /// Shared by every turn-end drain site (`StreamDone`/`Error` — in the overlay
    /// too — and an Esc interrupt) so they can't drift. See `docs/input/queue.md`.
    fn flush_next_queued(&mut self) -> bool {
        match self.conversation.app.drain_next_batch() {
            // The batch's Ctrl+V attachments dispatch with it — the whole
            // (placeholder, path) pairs, so start_turn can record each path on
            // the message carrying its placeholder (docs/input/image-paste.md).
            Some(QueuedTurn::Messages { texts, images }) => {
                self.start_turn(TurnInput { texts, images });
                true
            }
            Some(QueuedTurn::Shell(command)) => {
                self.run_shell(command);
                true
            }
            None => false,
        }
    }

    /// A turn-end snapshot landed: record the commit when it still belongs to
    /// this conversation, then dispatch what the turn-end deferred. A snapshot
    /// that started before a rewind (`checkpoint_epoch`) or whose history
    /// position no longer exists is dropped.
    pub(crate) fn on_checkpoint_done(&mut self, done: CheckpointDone) {
        if done.session_start {
            if let Some(commit) = done.commit {
                self.conversation
                    .recorder
                    .record_checkpoint(checkpoint::Checkpoint { after: 0, commit });
            }
            return;
        }
        let Some(pending) = self.conversation.checkpoint_pending.take() else {
            return;
        };
        super::timing::record("checkpoint.dispatch-wait", pending.began.elapsed());
        if !checkpoint_applies(
            &pending,
            &done,
            self.conversation.checkpoint_epoch,
            self.conversation.app.conversation.history.len(),
        ) {
            return;
        }
        if let Some(commit) = done.commit {
            self.conversation
                .recorder
                .record_checkpoint(checkpoint::Checkpoint {
                    after: done.after,
                    commit,
                });
        }
        if let Some(unheard) = pending.dispatch {
            self.dispatch_after_checkpoint(unheard);
        }
    }

    /// Drain a snapshot still in flight before the session ends, recording it
    /// if it still belongs to the conversation. Never dispatches the deferred
    /// turn: the session is closing. Bounded, so a stuck `git` cannot hold
    /// the process past `grace`.
    pub(crate) async fn settle_checkpoint_quietly(&mut self, grace: std::time::Duration) {
        if self.conversation.checkpoint_pending.is_none() {
            return;
        }
        let deadline = tokio::time::Instant::now() + grace;
        while self.conversation.checkpoint_pending.is_some() {
            let received =
                tokio::time::timeout_at(deadline, self.conversation.checkpoint_rx.recv()).await;
            let Ok(Some(done)) = received else {
                self.conversation.checkpoint_pending = None;
                return;
            };
            let Some(pending) = self.conversation.checkpoint_pending.take() else {
                return;
            };
            if checkpoint_applies(
                &pending,
                &done,
                self.conversation.checkpoint_epoch,
                self.conversation.app.conversation.history.len(),
            ) && let Some(commit) = done.commit
            {
                self.conversation
                    .recorder
                    .record_checkpoint(checkpoint::Checkpoint {
                        after: done.after,
                        commit,
                    });
            }
        }
    }
}

/// Whether a snapshot that landed still describes this conversation: it must
/// be the one requested (same `after`), from before any rewind (both epochs
/// agree with the session's), and the history must still reach its position.
fn checkpoint_applies(
    pending: &PendingCheckpoint,
    done: &CheckpointDone,
    epoch: u64,
    history_len: usize,
) -> bool {
    pending.after == done.after
        && pending.epoch == done.epoch
        && done.epoch == epoch
        && done.after <= history_len
}

impl Conversation {
    fn record_or_queue_user_turn(&mut self, input: TurnInput) -> Option<RecordedUserTurn> {
        // A snapshot or restore owns the work tree until its result arrives.
        // Queue before changing history or allowing the backend to edit.
        if self.checkpoint_pending() {
            self.app.queue_messages(input.texts, input.images);
            return None;
        }
        Some(record_user_turn(&mut self.app, input))
    }

    fn prepare_user_turn(&mut self, turn: &RecordedUserTurn) {
        self.app.begin_stream();
        self.app.count_user_input(&turn.prompt);
        self.app.count_input_images(turn.paths.len());
        self.clocks.start_turn();
        // Keep the existing working-directory and settings behavior; headless
        // and TUI still load the same instructions and memory before a turn.
        if self.app.settings().project_docs
            && let Ok(cwd) = std::env::current_dir()
        {
            self.app
                .set_user_instructions(project_doc::load_user_instructions_on_demand(&cwd));
            if !self.app.memory_frozen {
                self.app
                    .set_memory(super::config::load_memory_for_task(&cwd, &turn.prompt));
                self.app.memory_frozen = true;
            }
        }
    }

    fn launch_user_turn(&mut self, turn: RecordedUserTurn) {
        let context = context::context_messages_full(
            self.app.user_instructions.as_deref(),
            self.app.memory.as_deref(),
            self.app.listings.as_deref(),
            &self.app.conversation.history,
        );
        // 这一回合的上下文消息数（`ZEROTH_TIMING=1`）。上传字节数改由后端在
        // **每个真实请求**发出前用精确的 Content-Length 记录
        // （`LlmBackend::with_request_observer`）：在这里数 `text` 会漏掉工具
        // 参数和图片，而且工具循环里的每一轮都量不到
        // （`docs/providers/request-size.md`）。
        super::timing::note("request.messages", context.len() as u64);
        // The UserPromptSubmit hook must see the persisted transcript even
        // when the reply starts before the next host event-loop iteration.
        self.recorder.sync(
            &self.app.conversation.history,
            self.app.history_generation(),
        );
        self.recorder
            .record_phase(Some(super::recovery::Phase::Model));
        self.models.clear_synthetic_turn();
        self.spawn_reply(turn.prompt, turn.paths, context);
    }

    /// Stop tracking the in-flight turn **without blocking the event loop**,
    /// swapping in a fresh reply channel — both ends, in place.
    ///
    /// The backend observes cancellation *cooperatively*, but a real network
    /// backend can be parked in a blocking read (waiting for the response headers
    /// or the first SSE byte) for up to one op-timeout before it notices — so
    /// `join`ing the thread here would freeze the whole UI (spinner, timer,
    /// composer) for that long: the interrupt-lag bug. Instead we **detach** the
    /// thread (it exits on its own once its read returns and it re-checks the
    /// token) and mint a **fresh** channel. Any last event the dying thread emits
    /// goes to its old sender, whose receiver this call has just dropped, so it
    /// can never leak into the next turn (which spawns on the new sender). This
    /// replaces the old `cancel + join + drain` teardown wholesale — the channel
    /// swap is both the "thread stopped sending" guarantee *and* the drain. The
    /// detached handle is parked in `reaping`, swept when finished (invariant: a
    /// cancelled `LlmBackend` / `DummyAi` / `StallAi` / shell runner streams
    /// nothing further and returns within one op-timeout). See
    /// `docs/input/interrupt.md`.
    pub(crate) fn abandon_inflight(&mut self) {
        if let Some((cancel, handle)) = self.inflight.take() {
            cancel.cancel();
            self.reaping.push(handle);
        }
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.tx = tx;
        self.reply_rx = rx;
        self.clocks.end_turn();
    }
    /// Whether a snapshot or restore still owns the work tree — the headless
    /// idle rule and the input queue's gate.
    pub(crate) fn checkpoint_pending(&self) -> bool {
        self.checkpoint_pending.is_some() || self.restore_pending.is_some()
    }

    /// A rewind (`/clear`, a `/resume` load, a backtrack) makes any snapshot
    /// in flight describe a conversation that no longer exists: bump the
    /// epoch and forget the pending dispatch.
    pub(crate) fn invalidate_checkpoints(&mut self) {
        // Join first: the restore that follows rewinds the same private git
        // store, and two git processes must not hold its index at once.
        if let Some(pending) = self.checkpoint_pending.take() {
            let _ = pending.handle.join();
        }
        self.checkpoint_epoch = self.checkpoint_epoch.wrapping_add(1);
    }

    /// Start the turn-end snapshot on its own thread
    /// (`docs/state/checkpoint.md`). Returns whether the dispatch after the
    /// turn must wait for it; a disabled store or a snapshot already in
    /// flight dispatches immediately. A failed git step is a silent no-op
    /// (the TUI never dies for a checkpoint); the recorded line flushes with
    /// the loop's next `recorder.sync`.
    fn start_checkpoint_snapshot(&mut self) -> bool {
        if !self.checkpoints.is_enabled() || self.checkpoint_pending.is_some() {
            return false;
        }
        let after = self.app.conversation.history.len();
        let epoch = self.checkpoint_epoch;
        let store = self.checkpoints.clone();
        let tx = self.checkpoint_tx.clone();
        let message = format!("checkpoint after {after} items");
        let handle = std::thread::spawn(move || {
            let began = Instant::now();
            let commit = store.snapshot(&message);
            super::timing::record("checkpoint.snapshot", began.elapsed());
            let _ = tx.send(CheckpointDone {
                after,
                epoch,
                session_start: false,
                commit,
            });
        });
        self.checkpoint_pending = Some(PendingCheckpoint {
            after,
            epoch,
            began: Instant::now(),
            handle,
            dispatch: None,
        });
        true
    }

    /// Spawn the session backend on `prompt` and hold the turn's cancel token +
    /// thread handle, so a quit or an interrupt can stop it. The tail every
    /// model-facing turn start shares.
    fn spawn_reply(
        &mut self,
        prompt: String,
        images: Vec<PathBuf>,
        context: Vec<context::ContextMessage>,
    ) {
        let cancel = CancelToken::new();
        let handle =
            self.models
                .backend()
                .spawn(prompt, images, context, self.tx.clone(), cancel.clone());
        self.inflight = Some((cancel, handle));
    }
}

#[cfg(test)]
mod tests {
    use zeroth::app::{HistoryItem, Role};

    use super::*;

    #[test]
    fn recording_a_user_turn_preserves_the_batch_and_attachments() {
        let mut app = App::new();
        app.record_system_message("existing history");
        let recorded = record_user_turn(
            &mut app,
            TurnInput {
                texts: vec!["first [Image #1]".into(), "second [Image #1]".into()],
                images: vec![
                    ("[Image #1]".into(), PathBuf::from("first.png")),
                    ("[Image #1]".into(), PathBuf::from("second.png")),
                ],
            },
        );

        assert_eq!(app.conversation.history.len(), 3);
        assert_eq!(recorded.prompt, "first [Image #1]\nsecond [Image #1]");
        assert_eq!(
            recorded.paths,
            [PathBuf::from("first.png"), PathBuf::from("second.png")]
        );
        for (index, expected) in ["first.png", "second.png"].iter().enumerate() {
            let HistoryItem::Message(message) = &app.conversation.history[index + 1] else {
                panic!("user input was not recorded as a message");
            };
            assert_eq!(message.role, Role::User);
            assert_eq!(message.images, [PathBuf::from(expected)]);
        }
    }

    fn pending(after: usize, epoch: u64) -> PendingCheckpoint {
        PendingCheckpoint {
            after,
            epoch,
            began: Instant::now(),
            handle: std::thread::spawn(|| {}),
            dispatch: None,
        }
    }

    fn done(after: usize, epoch: u64) -> CheckpointDone {
        CheckpointDone {
            after,
            epoch,
            session_start: false,
            commit: Some("abc".to_string()),
        }
    }

    #[test]
    fn a_restore_result_only_applies_to_the_newest_request() {
        // `restore_to` bumps `restore_token` per request and joins the previous
        // worker before starting, so at most one restore is ever in flight. The
        // arrival check is what keeps a result that raced a *newer* request from
        // reporting a tree state it no longer describes.
        let applies = |pending_token: u64, done_token: u64, current: u64| {
            pending_token == done_token && done_token == current
        };
        assert!(applies(3, 3, 3), "the newest restore reports");
        assert!(
            !applies(3, 2, 3),
            "a result from the previous restore must not report"
        );
        assert!(
            !applies(3, 4, 4),
            "a result whose pending was already joined is stale"
        );
    }

    #[test]
    fn a_checkpoint_only_applies_to_its_own_unchanged_history() {
        assert!(checkpoint_applies(&pending(7, 1), &done(7, 1), 1, 7));
        assert!(
            checkpoint_applies(&pending(7, 1), &done(7, 1), 1, 9),
            "a later turn may have grown the history"
        );
        assert!(
            !checkpoint_applies(&pending(7, 1), &done(7, 1), 1, 6),
            "a rewind past the snapshot's position must drop it"
        );
        assert!(
            !checkpoint_applies(&pending(7, 1), &done(7, 2), 2, 7),
            "a result from another epoch is stale"
        );
        assert!(
            !checkpoint_applies(&pending(7, 1), &done(7, 1), 2, 7),
            "the session rewound after the snapshot started"
        );
        assert!(
            !checkpoint_applies(&pending(7, 1), &done(6, 1), 1, 7),
            "the result names a different history position"
        );
    }
}
