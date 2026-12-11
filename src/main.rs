//! 入口：搭在 [`zeroth`] 库上的薄终端壳。
//!
//! 这里只做四件事——detached-exec 钩子、CLI 解析、打开全屏屏幕、驱动事件
//! 循环。`-p` 时同一个会话改为无屏运行（`docs/cli/headless.md`），完全不创建
//! 屏幕。被驱动的机械在 [`tui`] 中，按领域一个模块摆放，和 `app/`、`ui/` 一致
//! （`docs/architecture/module-layout.md`）；真正的逻辑以可单测的纯函数放在
//! 库里。
//!
//! 下面的顺序是刻意的，有两个原因：
//!
//! **detached-exec 钩子必须是 [`main`] 的第一条语句。** 以
//! `{exe} __zeroth-detached-exec {cmd}` 启动的进程是 shell 运行器的子进程，
//! 不是 TUI。它必须在触碰 stdin/stdout 或启动任何线程（tokio 运行时和游标
//! 查询都算）之前 `setsid` 脱离控制终端并 `exec` `sh`；否则它会在调用者的
//! 管道上拉起一个 TUI，而 tty 脱离会静默失败（`docs/tools/tty-detach.md`）。
//!
//! **stdin 只有一个读者：** [`Screen::init`] 在 crossterm `EventStream` 创建
//! 之前，同步地通过 stdin 完成唯一一次游标位置查询（其它终端询问都搭这次
//! 读）。此后事件循环的 `EventStream` 是**唯一**的 stdin 读者；回复后端的
//! 线程只往通道里*发送*。第二个读者会吞掉游标位置（DSR）应答，那正是
//! “cursor position could not be read” 错误的来源。
//!
//! [`Screen::init`]: zeroth::term::Screen::init

use std::io;

use zeroth::cli;
use zeroth::term::Screen;

mod tui;

use tui::startup::{Startup, resolve_cli};

fn main() -> io::Result<()> {
    // 钩子必须最先，理由见模块文档：辅助进程 re-exec 之后不再返回，因此
    // 此前不能有任何东西碰终端。
    zeroth::subprocess::run_detached_exec_if_requested();
    // 在 tokio 或工作线程出现之前固定分配器参数，避免大块内存滞留在某个
    // 线程的 arena 里。
    let _ = zeroth_heap::tune();
    // 从环境选择界面语言（`ZEROTH_LANG` 优先，其次是 locale 变量）。英文
    // 保持为库的默认值，这样测试可以移植。
    zeroth::i18n::set_lang(zeroth::i18n::detect());
    // --continue/--resume 在这里变成 rollout *路径*，带引号的 [PROMPT] 作为
    // 首个回合同行，全部发生在 tokio 运行时或终端启动之前
    // （docs/cli/cli.md）。这样 --help/--version 和任何解析失败都打印在普通
    // cooked-mode 的 stdio 上并退出：不闪 TUI，也无需回卷 raw mode。
    let boot = match resolve_cli() {
        Ok(boot) => boot,
        Err(code) => std::process::exit(code),
    };
    // `-p --jobs`：一个进程里跑多个会话（docs/cli/batch.md）——每个 job 在
    // 有界池上跑同一套无屏运行。它自己管理线程和运行时，因此不进入下面的
    // 异步 main。
    if boot.print.as_ref().is_some_and(|opts| opts.jobs.is_some()) {
        std::process::exit(tui::batch::run(boot));
    }
    // `-p`：同一个会话不画屏幕（docs/cli/headless.md）——没有 viewport、raw
    // mode、游标查询或按键读取；运行状态就是进程状态，每一行都在写出时已
    // 刷新。
    if boot.print.is_some() {
        std::process::exit(headless_main(boot));
    }
    tui_main(boot)
}

#[tokio::main(flavor = "current_thread")]
async fn headless_main(boot: Startup) -> i32 {
    tui::headless::run(boot).await
}

#[tokio::main(flavor = "current_thread")]
async fn tui_main(boot: Startup) -> io::Result<()> {
    // 交互界面只有全屏一种（`docs/ui/full-screen.md`）：备用屏幕、整帧绘制。
    // `-p` 在上面已走无屏分支，这里不存在第二个 viewport 可选。
    let timing = tui::timing::TimingGuard::new("startup.init");
    // 没有终端（cron、CI、管道），或终端始终没回答游标查询：说清原因并指向
    // print 模式，而不是让 io::Error 的 Debug 形式收尾。init 在传播错误之前
    // 已回滚它设置过的模式。
    let mut term = match Screen::init() {
        Ok(term) => term,
        Err(err) => {
            let argv0 = std::env::args().next();
            eprintln!(
                "{}",
                cli::no_terminal_error(&cli::bin_name(argv0.as_deref()), &err.to_string())
            );
            std::process::exit(1);
        }
    };
    drop(timing);
    let result = tui::event_loop::run(&mut term, boot).await;
    // 无论循环是否以 I/O 错误失败，都无条件恢复终端（离开备用屏幕、关闭
    // raw mode、恢复光标），然后报告第一个错误。
    let restored = term.restore();
    // 退出提示（docs/cli/cli.md）：在 restore 之后打印，让两行都落在恢复后
    // 的正常终端流里。只有会话记录了一段对话时才显示（此时 `run` 返回活动
    // 的 rollout id），并且回显用户调用时的 bin 名（`argv[0]` 的 basename）。
    if let Ok(Some(session_id)) = &result {
        let argv0 = std::env::args().next();
        println!(
            "\n{}",
            cli::resume_hint(&cli::bin_name(argv0.as_deref()), session_id)
        );
    }
    result.map(|_| ()).and(restored)
}
