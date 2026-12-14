<div align="center">

<img src="assets/logo.png" alt="ZZZ" width="88" />

# ZZZ · Zeroth

**终端里的 AI 编程助手 · AI coding agent in your terminal · ターミナルの AI コーディングエージェント**

读代码、改文件、跑命令、验结果 —— 每一步都摊开给你看。<br/>
Read code, edit files, run commands, verify the result — every step in plain sight.<br/>
コードを読み、ファイルを変更し、コマンドを実行し、結果を確認する —— すべての手順が一目瞭然。

<p>
  <a href="https://github.com/dhjfgks/zzz/actions"><img src="https://github.com/dhjfgks/zzz/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-A6E3A1?style=flat-square&labelColor=181825" alt="License: Apache 2.0"></a>
  <a href="#安装"><img src="https://img.shields.io/badge/platform-Linux%20%7C%20macOS-89B4FA?style=flat-square&labelColor=181825" alt="Platforms: Linux and macOS"></a>
  <a href="https://www.rust-lang.org"><img src="https://img.shields.io/badge/rust-1.100.1-F5A97F?style=flat-square&logo=rust&logoColor=white&labelColor=181825" alt="Rust"></a>
  <a href="https://github.com/dhjfgks/zzz/releases"><img src="https://img.shields.io/badge/Version-0.0.0--dev.20261214.3-89DCEB?style=flat-square&labelColor=181825" alt="Version: 0.0.0-dev.20261214.3"></a>
  <a href="https://github.com/dhjfgks/zzz/stargazers"><img src="https://img.shields.io/github/stars/dhjfgks/zzz?style=social" alt="GitHub stars"></a>
</p>

<p>
  <a href="#-简体中文"><b>🇨🇳 简体中文</b></a> &nbsp;·&nbsp;
  <a href="#-english"><b>🇬🇧 English</b></a> &nbsp;·&nbsp;
  <a href="#-日本語"><b>🇯🇵 日本語</b></a>
</p>

</div>

> [!IMPORTANT]
> ## 🚧 正在施工 · Under construction · 建設中です
>
> 本仓库正在重新施工与打磨，界面、功能与文档都可能随时变化。
> This repository is under active construction — the UI, features and docs may change at any time.
> このリポジトリは現在積極的に開発中です。UI・機能・ドキュメントは予告なく変更される場合があります。
>
> **⭐ 欢迎先点个 Star 关注进度 · Please star us to follow along · 進捗を見守るには、まずスターをお願いします**
> 👉 [github.com/dhjfgks/zzz](https://github.com/dhjfgks/zzz/stargazers)

---

## 🇨🇳 简体中文

### 安装

```bash
curl -fsSL https://raw.githubusercontent.com/dhjfgks/zzz/main/install.sh | sh
```

也可以从 [Releases](https://github.com/dhjfgks/zzz/releases) 下载对应平台的归档包，
或从源码构建（见下方）。安装脚本默认拉取最新正式版；
用 `ZEROTH_VERSION=v0.1.0` 指定版本，用 `ZEROTH_INSTALL_DIR=/usr/local/bin` 指定安装目录。

启动后三步：

1. **`/login`** 接入提供商或本地模型 —— 没有密钥也能进离线演示模式，界面可以直接体验。
2. **`/model`** 选择模型。
3. 用一句话说清任务，确认权限提示，跟着输出看结果。

凭证与会话记录在 `~/.zeroth/`，不写进代码仓库。

<img src="assets/web/shots/demo.gif" alt="ZZZ 演示：工具调用、子代理、Web 搜索" width="100%" />

### 它是什么

一个用 Rust 写的终端 agent。默认把每一步都摊开：读了哪个文件、改了什么、命令输出了什么。
想介入随时介入，不想管就让它跑完。

- **看得见** —— 命令输出实时流式，代码变更带语法高亮与字符级 diff，多步任务附实时清单。
- **管得住** —— 四档权限模式，执行前可预览，可按会话放行。`Enter` 纠偏，`Esc` 中断，`Esc Esc` 回退到任意历史消息。
- **不锁模型** —— 云端 API、本地模型、任意 OpenAI 兼容端点都能接。
- **可扩展** —— Subagents、Skills、Hooks，以及 `AGENTS.md` 项目规范。
- **轻** —— 单个二进制，空闲时零 CPU、内存约 3 MB。
- **能接 MCP** —— 连接外部 MCP 服务器（stdio / HTTP），把它们的工具接进 agent 循环（`/mcp` 查看）。

> **Why "ZZZ"?**
> `zzz` 是仓库名，也是这台 Agent 的气质：睡着的时候也可靠——空闲时零 CPU、内存约 3 MB，
> 像睡着了一样安静；被叫醒时，第一行代码就干活。
> 项目原名 **Zeroth**，诞生于一次彻底的归零：放弃在既有图纸上修修补补的惯性，
> 把历史包袱、臃肿抽象和多余遥测一并清零，从第 `0` 行开始重建二十余个独立模块，
> 只为让终端里的 Agent 回到最本真的状态——极轻、极静、空闲如零，且从第一行起便完全属于自己。

### 模型接入

`/login` 接入，`/model` 切换；底栏显示当前模型、思考档位与上下文占用。

| 类型 | 提供商 |
| --- | --- |
| 云端 API | DeepSeek、OpenRouter、Anthropic、Cline、OpenCode Go、Ollama Cloud |
| 本地模型 | Ollama、LM Studio、llama.cpp |
| 自定义 | 任意 OpenAI 兼容服务 |

视觉模型自动识别图片输入，支持 Prompt Caching 的服务自动启用缓存，`Ctrl+T` 切换思考深度。

<details>
<summary>接入自定义 OpenAI 兼容提供商</summary>

在 `~/.zeroth/providers.toml` 追加（与内置列表合并，不覆盖）：

```toml
[providers.groq]
name = "Groq"
api_key_url = "https://console.groq.com/keys"

[providers.groq.kwargs]
api_base = "https://api.groq.com/openai/v1"
```

保存后在应用内 `/login` 与 `/model` 即可生效，无需重启。

</details>

### 快捷键

| 想做什么 | 怎么做 | | 想做什么 | 怎么做 |
| --- | --- | --- | --- | --- |
| 浏览命令 | `/` | | 中断当前轮次 | `Esc` |
| 查看快捷键 | `?` | | 回退到历史消息 | `Esc Esc` |
| 引用文件 | `@` | | 切换权限模式 | `Shift+Tab` |
| 引用 Skill | `$` | | 展开完整对话 | `Ctrl+O` |
| 执行 Shell | `!` | | 查看上下文占用 | `Ctrl+D` |
| 运行中纠偏 | `Enter` | | 切换思考深度 | `Ctrl+T` |
| 把追问排队 | `Tab` | | 粘贴图片 | `Ctrl+V` |
| 搜索输入历史 | `Ctrl+R` | | 切到后台运行 | `Ctrl+B` |

更细的说明直接在对话里问 —— 系统提示词带着当前构建的自我说明，会照着回答。

### 无界面模式

适合脚本、定时任务与 CI：

```bash
zeroth -p "解释这个报错并给出修复建议"
git diff origin/main | zeroth -p --output-format json "审查这个改动"
```

`--output-format` 支持 `text`、`json`、`stream-json`；`--max-turns` 限制轮数，
`--verbose` 输出运行日志。完整参数见 `zeroth --help`。

### 更新与版本渠道

```bash
zeroth update              # 跟随当前构建所在的渠道
zeroth update --channel rc # 显式切到预览版
```

版本号只有三种形态，`zeroth update` 认的就是它们：

| 渠道 | 版本形态 | 含义 |
| --- | --- | --- |
| `latest` | `0.4.2` | 正式版，默认 |
| `rc` | `0.4.2-rc.1` | 预览版，候选发布 |
| `dev` | `0.4.2-dev.20261205.1` | 开发版，两轮之间 |

`latest` 只升正式版，不会跳进预发布；`rc` 与 `dev` 也会收正式版。
环境变量 `ZEROTH_UPDATE_CHANNEL` 可覆盖，`ZEROTH_UPDATE_CHECK=0` 关闭检查。

<details>
<summary>从源码构建</summary>

需要 [rustup](https://rustup.rs) 与 C 编译器：

```bash
git clone https://github.com/dhjfgks/zzz
cd zzz
cargo install --path .
```

</details>

---

## 🇬🇧 English

### Install

```bash
curl -fsSL https://raw.githubusercontent.com/dhjfgks/zzz/main/install.sh | sh
```

Or download the archive for your platform from [Releases](https://github.com/dhjfgks/zzz/releases),
or build from source (see below). The installer fetches the latest stable release by default;
pin a version with `ZEROTH_VERSION=v0.1.0`, or pick an install dir with `ZEROTH_INSTALL_DIR=/usr/local/bin`.

Three steps after first launch:

1. **`/login`** to connect a provider or a local model — no key? Enter the offline demo mode and explore the UI.
2. **`/model`** to pick a model.
3. Describe the task in one sentence, confirm the permission prompts, and follow the output.

Credentials and sessions live in `~/.zeroth/`, never in your code repository.

<img src="assets/web/shots/demo.gif" alt="ZZZ demo: tool calls, subagents, web search" width="100%" />

### What it is

A terminal agent written in Rust. Every step is laid out in the open by default:
which file was read, what changed, what the command printed. Intervene whenever you like —
or let it run to completion.

- **Visible** — streaming command output, syntax-highlighted changes with character-level diffs, live checklists for multi-step tasks.
- **Under control** — four permission modes, previews before execution, per-session approvals. `Enter` steers, `Esc` interrupts, `Esc Esc` rewinds to any earlier message.
- **Model-agnostic** — cloud APIs, local models, any OpenAI-compatible endpoint.
- **Extensible** — subagents, skills, hooks, and `AGENTS.md` project conventions.
- **Light** — a single binary; zero CPU at idle, ~3 MB of RAM.
- **MCP-ready** — connect external MCP servers (stdio / HTTP) and their tools join the agent loop (`/mcp` to inspect).

> **Why "ZZZ"?**
> `zzz` is the repository name, and the temperament of this agent: dependable even asleep —
> zero CPU and ~3 MB at idle, quiet as sleep itself; woken up, the very first line of code goes to work.
> The project was originally named **Zeroth**, born of a total reset to zero: abandoning the habit of
> patching old blueprints, clearing out historical baggage, bloated abstractions and surplus telemetry,
> and rebuilding twenty-odd independent modules from line `0` — so the terminal agent returns to its
> purest state: extremely light, extremely quiet, idle like zero, and entirely its own from the first line.

### Models

Connect with `/login`, switch with `/model`; the status bar shows the current model,
thinking tier and context usage.

| Kind | Providers |
| --- | --- |
| Cloud APIs | DeepSeek, OpenRouter, Anthropic, Cline, OpenCode Go, Ollama Cloud |
| Local models | Ollama, LM Studio, llama.cpp |
| Custom | Any OpenAI-compatible service |

Vision models pick up image input automatically, prompt-caching services get caching for free,
and `Ctrl+T` cycles the thinking depth.

<details>
<summary>Adding a custom OpenAI-compatible provider</summary>

Append to `~/.zeroth/providers.toml` (merged with the built-in list, never overwritten):

```toml
[providers.groq]
name = "Groq"
api_key_url = "https://console.groq.com/keys"

[providers.groq.kwargs]
api_base = "https://api.groq.com/openai/v1"
```

Save, and it takes effect in `/login` and `/model` immediately — no restart.

</details>

### Keybindings

| Goal | How | | Goal | How |
| --- | --- | --- | --- | --- |
| Browse commands | `/` | | Interrupt the current turn | `Esc` |
| Show keybindings | `?` | | Rewind to a history message | `Esc Esc` |
| Reference a file | `@` | | Switch permission mode | `Shift+Tab` |
| Reference a skill | `$` | | Expand the full conversation | `Ctrl+O` |
| Run shell | `!` | | Show context usage | `Ctrl+D` |
| Steer mid-turn | `Enter` | | Switch thinking depth | `Ctrl+T` |
| Queue a follow-up | `Tab` | | Paste an image | `Ctrl+V` |
| Search input history | `Ctrl+R` | | Send to background | `Ctrl+B` |

For anything finer, just ask in the conversation — the system prompt carries this build's
self-description and will answer accordingly.

### Headless mode

For scripts, cron jobs and CI:

```bash
zeroth -p "explain this error and suggest a fix"
git diff origin/main | zeroth -p --output-format json "review this change"
```

`--output-format` accepts `text`, `json` and `stream-json`; `--max-turns` caps the rounds,
`--verbose` prints run logs. See `zeroth --help` for the full list.

### Updates & release channels

```bash
zeroth update              # follow your build's channel
zeroth update --channel rc # explicitly switch to the preview channel
```

Versions come in exactly three shapes, and `zeroth update` recognizes all of them:

| Channel | Version shape | Meaning |
| --- | --- | --- |
| `latest` | `0.4.2` | Stable release (default) |
| `rc` | `0.4.2-rc.1` | Preview / release candidate |
| `dev` | `0.4.2-dev.20261205.1` | Development builds between rounds |

`latest` only moves to stable releases — never into a pre-release; `rc` and `dev` also receive
stable releases. `ZEROTH_UPDATE_CHANNEL` overrides the channel; `ZEROTH_UPDATE_CHECK=0` disables checks.

<details>
<summary>Build from source</summary>

Requires [rustup](https://rustup.rs) and a C compiler:

```bash
git clone https://github.com/dhjfgks/zzz
cd zzz
cargo install --path .
```

</details>

---

## 🇯🇵 日本語

### インストール

```bash
curl -fsSL https://raw.githubusercontent.com/dhjfgks/zzz/main/install.sh | sh
```

または [Releases](https://github.com/dhjfgks/zzz/releases) から対応プラットフォームのアーカイブをダウンロードするか、
ソースからビルドしてください（下記参照）。インストーラーはデフォルトで最新の安定版を取得します。
`ZEROTH_VERSION=v0.1.0` でバージョンを指定し、`ZEROTH_INSTALL_DIR=/usr/local/bin` でインストール先を指定できます。

初回起動後の3ステップ：

1. **`/login`** でプロバイダーまたはローカルモデルに接続 —— キーがなくてもオフラインのデモモードで UI を体験できます。
2. **`/model`** でモデルを選択します。
3. タスクを一文で伝え、権限プロンプトを確認し、出力を見ながら進めます。

認証情報とセッションは `~/.zeroth/` に保存され、コードリポジトリには書き込まれません。

<img src="assets/web/shots/demo.gif" alt="ZZZ デモ：ツール呼び出し、サブエージェント、Web検索" width="100%" />

### これは何ですか

Rust で書かれたターミナルエージェントです。デフォルトではすべてのステップが可視化されます：
どのファイルを読んだか、何が変更されたか、コマンドの出力は何か。いつでも介入でき、
任せれば最後まで実行します。

- **見える** —— コマンド出力はリアルタイムにストリーミングされ、コード変更はシンタックスハイライトと文字単位の diff で表示され、複数ステップのタスクにはライブチェックリストが付きます。
- **コントロール可能** —— 4段階の権限モード、実行前のプレビュー、セッションごとの承認。`Enter` で方向修正、`Esc` で中断、`Esc Esc` で任意の履歴メッセージまで巻き戻せます。
- **モデルに依存しない** —— クラウド API、ローカルモデル、任意の OpenAI 互換エンドポイントに対応します。
- **拡張可能** —— サブエージェント、スキル、フック、そして `AGENTS.md` プロジェクト規約。
- **軽量** —— 単一のバイナリ、アイドル時 CPU 使用率ゼロ、メモリ約 3 MB。
- **MCP 対応** —— 外部 MCP サーバー（stdio / HTTP）に接続し、そのツールをエージェントのループに組み込めます（`/mcp` で確認）。

> **Why "ZZZ"?**
> `zzz` はリポジトリ名であり、このエージェントの気質でもあります。眠っているときも信頼できる——
> アイドル時は CPU 使用率ゼロ、メモリ約 3 MB で、眠るように静かです。そして目覚めれば、
> 最初の一行のコードから働き始めます。
> プロジェクトの元の名前 **Zeroth** は、徹底したゼロからの再出発によって生まれました。
> 既存の設計図を継ぎはぎする習慣を捨て去り、歴史的なしがらみ、膨らんだ抽象化、
> 不要なテレメトリを一掃し、第 `0` 行から二十余りの独立モジュールを再構築しました。
> ターミナルのエージェントを最も本質的な姿——極めて軽く、極めて静かで、アイドル時はゼロのように、
> そして最初の一行から完全に自分自身のものとして——取り戻すためです。

### モデル接続

`/login` で接続し、`/model` で切り替えます。ステータスバーには現在のモデル、
思考レベル、コンテキスト使用量が表示されます。

| 種類 | プロバイダー |
| --- | --- |
| クラウド API | DeepSeek、OpenRouter、Anthropic、Cline、OpenCode Go、Ollama Cloud |
| ローカルモデル | Ollama、LM Studio、llama.cpp |
| カスタム | 任意の OpenAI 互換サービス |

ビジョンモデルは画像入力を自動的に認識し、Prompt Caching 対応サービスでは自動でキャッシュが有効になります。
`Ctrl+T` で思考の深さを切り替えます。

<details>
<summary>カスタム OpenAI 互換プロバイダーの追加</summary>

`~/.zeroth/providers.toml` に追記します（組み込みリストとマージされ、上書きされません）：

```toml
[providers.groq]
name = "Groq"
api_key_url = "https://console.groq.com/keys"

[providers.groq.kwargs]
api_base = "https://api.groq.com/openai/v1"
```

保存すれば再起動なしでアプリ内の `/login` と `/model` に即座に反映されます。

</details>

### ショートカット

| 目的 | 方法 | | 目的 | 方法 |
| --- | --- | --- | --- | --- |
| コマンド一覧 | `/` | | 現在のターンを中断 | `Esc` |
| ショートカット表示 | `?` | | 履歴メッセージへ巻き戻し | `Esc Esc` |
| ファイルを参照 | `@` | | 権限モード切替 | `Shift+Tab` |
| スキルを参照 | `$` | | 会話全文を展開 | `Ctrl+O` |
| シェル実行 | `!` | | コンテキスト使用量 | `Ctrl+D` |
| 実行中に方向修正 | `Enter` | | 思考の深さを切替 | `Ctrl+T` |
| 追問をキュー | `Tab` | | 画像を貼付 | `Ctrl+V` |
| 入力履歴を検索 | `Ctrl+R` | | バックグラウンドへ | `Ctrl+B` |

さらに詳しい説明は会話の中でそのまま聞いてください —— システムプロンプトには
このビルド自身の説明が含まれており、それに沿って答えます。

### ヘッドレスモード

スクリプト、cron ジョブ、CI 向け：

```bash
zeroth -p "explain this error and suggest a fix"
git diff origin/main | zeroth -p --output-format json "review this change"
```

`--output-format` は `text`、`json`、`stream-json` に対応し、`--max-turns` でターン数を制限、
`--verbose` で実行ログを出力します。全パラメータは `zeroth --help` を参照してください。

### アップデートとリリースチャンネル

```bash
zeroth update              # 現在のビルドのチャンネルに従う
zeroth update --channel rc # プレビュー版へ明示的に切り替え
```

バージョン番号には3つの形式しかなく、`zeroth update` はそれらを認識します：

| チャンネル | バージョン形式 | 意味 |
| --- | --- | --- |
| `latest` | `0.4.2` | 安定版（デフォルト） |
| `rc` | `0.4.2-rc.1` | プレビュー版、リリース候補 |
| `dev` | `0.4.2-dev.20261205.1` | ラウンド間の開発版 |

`latest` は安定版のみに移行し、プレリリースには入りません。`rc` と `dev` は安定版も受け取ります。
環境変数 `ZEROTH_UPDATE_CHANNEL` で上書きでき、`ZEROTH_UPDATE_CHECK=0` でチェックを無効化できます。

<details>
<summary>ソースからビルド</summary>

[rustup](https://rustup.rs) と C コンパイラが必要です：

```bash
git clone https://github.com/dhjfgks/zzz
cd zzz
cargo install --path .
```

</details>

---

## 协议 · License · ライセンス

[Apache License 2.0](LICENSE)，Copyright 2026 BlackCat。

> **NOTE**
> 上游署名与归属声明（NOTICE）见：
> [github.com/yxxbc/Zeroth/blob/main/NOTICE](https://github.com/yxxbc/Zeroth/blob/main/NOTICE)
> （raw 直达：<https://raw.githubusercontent.com/yxxbc/Zeroth/main/NOTICE>）

第三方依赖的许可证与署名见 [THIRD_PARTY.md](THIRD_PARTY.md)：
所有字体、捆绑 skills 与 Cargo 依赖的来源与许可证都在其中。

感谢 [litemiyu](https://github.com/miyu-agent/litemiyu) 在低内存设计上的启发，以及 [ratatui](https://ratatui.rs) 与 [crossterm](https://github.com/crossterm-rs/crossterm) 提供的终端 UI 基础。
