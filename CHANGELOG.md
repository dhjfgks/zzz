# Changelog

All notable changes to Zeroth are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses
[semantic versioning](https://semver.org/spec/v2.0.0.html): a version is
`X.Y.Z` (latest), `X.Y.Z-rc.N` (rc) or `X.Y.Z-dev.DATE.N` (dev).

## [Unreleased]

### Fixed

- `glob` and `grep` write every path as a JSON string (`"src/main.rs":12:…`) and
  parse `rg --null` internally, so a filename containing newlines, carriage
  returns or colons can neither split a row nor forge a `file:line:` prefix.
  The TUI unquotes paths for display and links; old unquoted output still parses.
- On macOS, glob matching normalizes the pattern and walked path to NFC before
  comparing, matching APFS's normalization-insensitive `read`/`open`: an NFC
  pattern now finds an NFD on-disk name instead of reporting a different result
  from the two tools.

- A lone file path with spaces or non-ASCII characters now becomes one clickable
  link row instead of a few fragments: the whole line is the target, with spaces
  and UTF-8 bytes percent-encoded in its `file://` URI. A prose line that merely
  starts with a path still links only that token; a relative path still resolves
  against the session cwd, and a missing file still reports `file not found`
  when opened.

### Changed

- The agent prompt now states the shell rule for a path whose name begins with
  `-`: write it as `./-name` or put `--` before the operand list.

### Added

- Tool details settle as soon as each call ends. While a turn is in flight, a
  finished tool keeps one branch line — `Edit(f) · +1 -1`, `Read(f) · 16 lines`,
  or a command's first output/error line — and only the running call keeps its
  live tail. Click or Ctrl+O expands the body; the turn-end C11 collapse is
  unchanged.

- `/usage` opens a read-only ledger of every request since launch — requests,
  input/output, cache reads/writes and the cache share, as the provider reported
  them. The footer's second row keeps only the context gauge and the background
  shell count; the lifetime tally moved to this page, and `/context` dropped its
  `Since launch` row so the same ledger has one home.

- The input box keeps a text selection: drag inside it to select, `Cmd+A` (or
  `Ctrl+Shift+A` where the terminal does not forward `Cmd`), and typing or
  `Backspace` replaces the selected run in one step.

## [0.0.0-dev] - 2026-12-06

First development build of the rebuilt Zeroth: a terminal agent that keeps the
whole conversation in context, drives real tools, and stays out of the way.

### Added

- Full-screen terminal UI: streaming replies with syntax-highlighted diffs, a
  live task checklist, an inline permission prompt, and a status strip carrying
  the model, the thinking level and the context gauge.
- Tools: `read`, `write`, `edit`, `bash`, `grep`, `glob`, web search and fetch,
  memory, tasks, and `AskUserQuestion`.
- Subagents: a typed roster, background agents, and `agentsend` / `agentswait`
  for following one up after it settles.
- Skills, lifecycle hooks, and `AGENTS.md` project instructions.
- Providers: DeepSeek, OpenRouter, Anthropic, Cline, OpenCode Go and Ollama
  Cloud over their own wire formats, plus local servers (Ollama, LM Studio,
  llama.cpp) and any OpenAI-compatible endpoint from `providers.toml`.
- Prompt caching on the wires that need explicit breakpoints, and reasoning
  replay across tool rounds on all three wire formats.
- Headless mode (`zeroth -p`) with `text`, `json` and `stream-json` output.
- Sessions: `/resume`, per-directory model selection, checkpoints, Esc-Esc
  backtrack, and `/compact` with a context-usage breakdown.
- Update checks with three channels — `latest`, `rc`, `dev` — chosen from the
  installed version's own shape.

### Changed

- The codebase is its own project from top to bottom: every crate, prompt,
  script and test carries Zeroth's own expression, measured rather than
  asserted. `THIRD_PARTY.md` lists what is redistributed from elsewhere.

[Unreleased]: https://github.com/yxxbc/Zeroth/compare/v0.0.0-dev...HEAD
[0.0.0-dev]: https://github.com/yxxbc/Zeroth/releases/tag/v0.0.0-dev
