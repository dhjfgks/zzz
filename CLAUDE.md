# CLAUDE.md

Guidance for Claude Code in this repository.

**[`AGENTS.md`](AGENTS.md) governs what you run and when** — read it before your
first edit. It maps a change to the smallest check that can fail, lists what
differs on macOS, and runs `scripts/preflight.sh --smoke`. This file is the
architecture map: how the code works, and the invariants that break silently
when you get them wrong.

## What this is

Zeroth is a full-screen terminal coding agent: one Rust binary (edition 2024)
that owns the alternate screen through a custom frame painter over crossterm,
runs a tokio `select!` loop, and drives an agentic tool loop over four wire
formats (Chat Completions, Responses, Anthropic Messages, Ollama native). It
runs interactively or headless (`-p`; no screen, not a second interface).
Design rationale: `docs/design.md`. Module map:
`docs/architecture/module-layout.md`. Every area has a page under `docs/`.


## Commands

```bash
cargo run                                   # the TUI
cargo test --lib <module>::                 # the loop after an edit
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test                                  # once, before calling it done
cargo doc --no-deps --lib
cargo build && scripts/smoke.sh <id>        # the terminal boundary
scripts/smoke.sh --list                     # phases, tags, durations
scripts/preflight.sh --smoke                # is this machine fit to run the gate
```

The per-change test matrix, what each command costs, and the macOS baseline are
in [`AGENTS.md`](AGENTS.md). `target/` is an incremental cache (a symlink into
mbx's store on this machine): never `rm -rf` it; `cargo clean -p zeroth` fixes a
stale link.

## Architecture at a glance

- **`src/lib.rs`** — the library and the testable core. Pure, unit-tested logic
  lives in `app`, `stream`, `ui`, `textarea`, `file_search`, `session`,
  `history`, `context`, plus the pure cores of `frame`/`paste`/`subprocess`.
- **`src/main.rs`** — a small shell: the detached-exec hook, CLI resolution, the
  screen, the loop.
- **`src/tui/`** — the binary-private tree that drives the async loop
  (`event_loop`, `turn`, `stream`, `agent`, `background`, `permission`, `ask`,
  `view`, `commit`, `models`, …) with `Session` in `mod.rs`. Every handler is an
  `impl Session` block in its area module.
- **`src/app/`, `src/ui/`, `src/stream/`** are directories of per-area modules,
  re-exported by name — never a glob — so `tests/api_surface.rs` locks the public
  surface.
- **`/cd` moves where work happens, not where the session is filed**
  (`docs/state/change-directory.md`): one `workdir::WorkDir` handle reaches the
  tool executor, both shells and the footer; the permissions project,
  checkpoints, skills and rollout stay keyed to the launch directory.
- **The backend seam** is `stream::ReplySource`; `llm::LlmBackend` implements it
  and runs the tool loop (`llm::agent::run_agent`) over
  `llm::exec::ToolExecutor`. The offline demo is `stream::dummy` (`DummyAi`), a
  registry of scenarios.
- **Headless** `-p` reuses the same `Session` over `Screen::headless`
  (`docs/cli/headless.md`).
- **Boundary vs pure:** `src/tui/`, `term.rs`, the clipboard read, the session
  recorder and the input-history store are I/O; smoke covers them, not unit
  tests. Keep logic out of the boundary and in pure helpers it calls.

## The four invariants

Break one and a whole class of bugs returns. The tests and smoke phases named
below are the canaries.

1. **One stdin reader, created after the init cursor query.** `Screen::init`
   performs the DSR read once, synchronously, before the crossterm
   `EventStream` exists. Any other question for the terminal rides in that same
   read (`term::query`), and keys typed before it are replayed
   (`take_typeahead`). Never add a second reader. The detached-exec hook
   (`subprocess::run_detached_exec_if_requested`) must stay the **first
   statement** of `main()`, before the runtime or any terminal I/O.
2. **Greedy word-wrap is prefix-stable.** `ui::wrap_text` changes only the last
   wrapped line when text is appended. The full-screen tail renders the whole
   streaming reply each frame, but the wrap algorithm's stability is what keeps
   a growing paragraph from reflowing rows above it. Do not change the wrap
   algorithm or the markdown/highlight renderers without the three locking tests
   (`incremental_commits_reconstruct_the_whole_reply`,
   `stream_render_is_prefix_stable_over_every_prefix`,
   `streamed_code_never_recolours_a_committed_row`).
3. **The app owns the screen and its scroll window.** Every frame is composed
   from `App`/history into the alternate screen and diffed against the previous
   frame (`Screen::draw_full_with_tail`); nothing is committed to terminal
   scrollback. Ctrl+Home/End and PgUp/PgDn move the app's window (`full_top`);
   the first row of the window is pinned so a prompt stays with its reply. A
   resize invalidates the frame and repaints from history; only a width change
   invalidates wrapped-line caches. The frame is atomic inside a synchronized
   update, the cursor is shown only at its final seat, and `Screen::restore`
   leaves the alternate screen even after a panic.
4. **Tool calls interleave with text.** A `ToolStart` finalises the assistant
   text before it as its own history message. A parallel batch is announced up
   front (`ToolBatch` → `App::tool_queue`); the running call shows live while its
   siblings show `⎿ Waiting…`, and execution stays sequential. Ctrl+O is the full
   transcript, built incrementally by `ui::TranscriptCache`; every event lands in
   `App` history whether an overlay is up or not, and the frame is recomposed
   when the overlay closes. An open agent session view is the one view whose
   transcript is painted instead of the main conversation (`viewed_agent`).

## Data flow

`select!` runs over five sources: input, reply events, draw ticks, `@`-search
results, and finished Ctrl+V clipboard reads. Every state change schedules a
frame; the scheduler coalesces ordinary requests to 120 fps
(`MIN_FRAME_INTERVAL`), but a key that edits the composer gets its own 2 ms
urgent floor (`URGENT_FRAME_INTERVAL`, after the paste-burst check) so typing
does not queue behind an animation tick, and while a turn is active the draw
branch re-arms a 32 ms animation frame.

`Submit(text)` → `tui::turn::Session::start_turn`: record, spawn one
`ReplySource`. **Enter during a turn steers** it: the backend drains the shared
`SteerQueue` at every round boundary, and `StreamEvent::Steered` lands the
message as a real user bubble. **Tab queues** a separate follow-up turn.
`!command` runs locally as its own shell turn (queued if a turn is running).

The backend interleaves `Chunk`, `ThinkingStart`/`ThinkingChunk`/`ThinkingEnd`,
`ToolCallDelta`, `ToolStart`/`ToolOutput`/`ToolEnd`, `Usage`, then `StreamDone`
or `Error`. Esc mid-turn cancels and either keeps the partial (resolving every
in-flight call as failed, with the red notice and receipt) or, when nothing had
streamed, undoes the submission. Every turn end dispatches **one** queued entry.
`/clear` mid-turn is a kill: cancel, reap, drain, wipe, repaint.

## Conventions

- **Styling is centralized** in `ui/theme.rs`: glyphs and geometry are consts,
  colours are accessors reading the active theme's `Palette` in `ui/palette.rs`.
  No `Color::Rgb` outside `palette.rs`; a new colour is a new palette role in
  every theme table (`docs/ui/theme.md`).
- **All width math goes through `cols()`**, never `chars().count()`. Every paint
  that hands cells to the backend goes through `term::visible_cells` — the frame
  and overlay paths share it, and missing one revives the wide-glyph bug in that
  view alone (`docs/ui/table-streaming.md`).
- **The input is a `textarea::TextArea`**, never a `String`. Route edits through
  it; size fields with `ui::layout::text_field_width` so the caret keeps a cell
  (`docs/input/textarea.md`).
- **Never build a `Value` tree of a body you read a few fields out of**, and
  never allocate anything picture-sized per turn. Bound network reads; decode a
  PNG at its fitted size (`images::fitted`); stream the request body
  (`llm::body::streamed_request`, `docs/architecture/memory.md`).
- **A picture is reserved in `ui` and drawn at the boundary**: line builders call
  `images::place` and emit marked blank rows; `ImageStore::stamp` runs in all
  four paint paths (`docs/ui/images.md`).
- **A framed view hugs its rules**, and on a short terminal it sheds rows
  before its top extends the app-owned tail (`ui::view_flow`,
  `docs/ui/view-flow.md`).
- **A lifecycle-hook event is one defaulted method on `llm::hooks::HookSink`
  plus one call site.** Anything a hook blocks on must poll the turn's
  `CancelToken` (`docs/tools/hooks.md`).
- **Tool schemas are short and concrete.** The path params say "the absolute
  path to …" and stop; every word rides every request.
- **The agent's own name is one constant**: `zeroth::APP_NAME`. Ported sentences
  keep their source tool's name unless you change it deliberately.
- **A brand mark is one pure table**: provider/model/host → `brand::Brand` →
  glyph + tone (`docs/brand-icons.md`). Never inline a lookup at a call site,
  never add a brand colour — the tone is a palette role.
- **The README is the front door, not the manual.** Mechanism goes in `docs/`,
  changes in `CHANGELOG.md`.
- **Working style: TDD.** No production code before a failing test you watched
  fail. `src/main.rs` + `src/tui/` are the exception — verify with the app and
  smoke. For non-trivial features: explore, ask, propose 2–3 designs, agree,
  write it in `docs/`, and update `docs/design.md` when behaviour changes.

## Where the detail lives

`docs/` is categorized. Start at `docs/design.md` and
`docs/architecture/module-layout.md`, then the page for the area:

- `docs/architecture/` — async loop, compact, context/usage counting, memory,
  token estimate, dummy backend, herdr, plus the measured input-latency and
  concurrency notes.
- `docs/input/` — textarea, history/search/persistence, queue, paste, image
  paste, file search, shell commands, backtrack, interrupt.
- `docs/ui/` — theme, layout, images, tool cells/streaming/groups, view flow,
  the pickers, overlays, footer/header/status.
- `docs/tools/` — tools, bash/interactive shell, background, hooks, native web tools, ask,
  tasks, skills, scratchpad, tty detach.
- `docs/providers/` — every wire, sign-in, caching, offline, usage, reasoning,
  fast mode, local models.
- `docs/state/` — resume, rollouts, checkpoints, permissions, settings,
  per-directory state, trust/config review.
- `docs/ops/` — release, smoke, update, binary size, build time.
- `docs/agents/`, `docs/cli/` — subagents/agent tools, and CLI/headless/update.
