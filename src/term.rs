//! 全屏终端边界——应用独占整个 alternate screen。
//!
//! 交互式界面只有全屏一种（`docs/ui/full-screen.md`）：[`Screen::init`] 在 raw
//! mode 中完成唯一一次启动查询（光标位置、图形能力、等待期间键入的按键），
//! 随后切换到 alternate screen，并把整个终端交给
//! [`Screen::draw_full_with_tail`]：每帧从历史合成到后台缓冲区，与上一帧 diff
//! 后写出，不再向主屏幕的 scrollback 提交任何东西。
//!
//! `-p` 的同一次运行使用 [`Screen::headless`]（`docs/cli/headless.md`）：没有
//! raw mode、没有查询、没有终端读取，所有绘制都是空操作。
//!
//! 和 `main.rs` 一样，这是由 `scripts/smoke.sh` 验证的 I/O 边界。几何策略
//! （光标落在哪里、overlay 如何 diff、宽字形阴影如何跳过）都是库里的纯函数，
//! 有单元测试覆盖；屏幕的其余簿记由 smoke 覆盖。

use std::collections::VecDeque;
use std::io::{self, Stdout, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::buffer::{Buffer, Cell, CellDiffOption, CellWidth};
use ratatui::crossterm::cursor::{Hide, Show};
use ratatui::crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
    KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::terminal::{
    BeginSynchronizedUpdate, Clear as CrosstermClear, ClearType as CrosstermClearType,
    EndSynchronizedUpdate, EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode,
    enable_raw_mode,
};
use ratatui::crossterm::{execute, queue};
use ratatui::layout::{Position, Rect};
use ratatui::style::Color;
use ratatui::text::Line;
use ratatui::widgets::{Paragraph, Widget};
use rustix::termios::{OptionalActions, SpecialCodeIndex};

use crate::app::App;
use crate::images::{self, ImageStore};
use crate::links;
use crate::ui;

pub mod query;

/// 全屏 `draw_full_with_tail` 在几何信息之外携带的每帧额外数据：滚动到底提示条是否应显示（读者已向上滚动）。
pub struct FramePaint {
    /// 在会话最后一行绘制 `↓ Jump to latest message` 提示条——当窗口向上滚动、不再跟随尾部时为 true。
    pub jump: bool,
    /// 视口离开底部之后新到的行数，提示条把它写成 `↓ 12 new`；0 时只写「跳到最新」。
    pub unseen: u64,
}

/// 应用独占的 alternate screen：全屏绘制的 I/O 边界。
pub struct Screen {
    sink: CrosstermBackend<Target>,
    /// 完整的终端区域，`(0, 0, width, height)`。
    canvas: Rect,
    /// 上一次 [`resized`](Screen::resized) 是否改变了**宽度**。高度变化不影响
    /// 换行，调用方只需按原宽度重绘；宽度变化则要重新换行整段会话尾部。
    width_changed: bool,
    /// 上一帧写出的完整屏幕——[`draw_full`] 和 [`draw_overlay`] 都拿它做 diff
    /// 基线，因此未变化的帧（静止的页面、只有光标移动的帧）什么都不写，
    /// 终端上的鼠标选择不会被重写单元格打断（`docs/ui/overlay-repaint.md`）。
    ///
    /// [`draw_full`]: Screen::draw_full
    /// [`draw_overlay`]: Screen::draw_overlay
    overlay_prev: Option<Buffer>,
    /// 可复用的整屏后台缓冲区，使每个绘制 tick 都不必重新分配 `Buffer`。
    overlay_scratch: Option<Buffer>,
    /// [`init`] 是否推送了 kitty 键盘增强标志（以便终端把 Shift+Enter 与
    /// Enter 区分开来——见 `docs/input/shift-enter.md`）。记录它，是为了让
    /// [`restore`] 和 panic hook 只在我们确实推送过时才**弹出**栈；当设置了
    /// `ZEROTH_DISABLE_KEYBOARD_ENHANCEMENT` 逃生开关时为 `false`。
    ///
    /// [`init`]: Screen::init
    /// [`restore`]: Screen::restore
    kbd_flags: bool,
    /// 是否用 OSC 8 超链接转义包裹带链接标记的单元格，以便换行的 URL 能完整
    /// 打开（`docs/ui/links.md`）。在 [`init`] 时从 `ZEROTH_HYPERLINKS` 读取
    /// （默认开启）。关闭时仍会剥离链接载体——驻留 id 绝不能作为真实下划线
    /// 颜色被绘制——只是不写转义序列。
    ///
    /// [`init`]: Screen::init
    links_enabled: bool,
    /// 终端的图形能力以及为其编码的图片（`docs/ui/images.md`）。在 [`init`]
    /// 中构建一次——来自环境和 `TIOCGWINSZ`；如果这些都没有给出信息，则来自
    /// 光标查询读取过程中终端自己的回答，绝不使用它自己的 stdin reader
    /// （不变量 1；`images::Detection` 解释了那样做的代价）。每条绘制路径都在
    /// 单元格发出之前通过它给保留块打上戳记，这就是 [`visible_cells`] 规则：
    /// 跳过戳记的路径只会在该视图中显示出空白行。
    ///
    /// [`init`]: Screen::init
    images: ImageStore,
    /// [`init`] 的启动读取中捕获到的、并非终端回答的内容：它在等待期间键入
    /// 的按键（`term::query`）。循环通过 [`take_typeahead`] 一次性取走它们，
    /// 并在第一次 `select!` 之前重放——这样应用启动期间键入的任何内容都不会
    /// 因为必须先进行的读取而丢失。
    ///
    /// [`init`]: Screen::init
    /// [`take_typeahead`]: Screen::take_typeahead
    early_keys: Vec<u8>,
    /// 一个背后没有终端的屏幕——headless 运行所用
    /// （[`headless`](Screen::headless)，`docs/cli/headless.md`）：每个会绘制
    /// 的方法都会立即返回，因此会话完整运行但不显示任何内容。
    headless: bool,
    /// 上一次全屏帧的光标位置（及可见性）——它让未变化的帧保持完全静默，
    /// 从而终端上对屏幕的选择得以保留。
    screen_seat: Option<(u16, u16, bool)>,
}

/// 屏幕的转义序列去向：终端——或者，对于保留会话但不显示任何内容的 headless
/// 运行，则是无处可去（`docs/cli/headless.md`）。这个 sink 是
/// [`Screen::headless`] 提前返回之下的纵深防御：stdout 是 headless 运行的
/// 回答，任何到达那里的转义序列都会破坏脚本解析的 JSON。
enum Target {
    Live(Stdout),
    Discard,
}

impl Write for Target {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Self::Live(out) => out.write(buf),
            Self::Discard => Ok(buf.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Live(out) => out.flush(),
            Self::Discard => Ok(()),
        }
    }
}

/// headless 屏幕假装拥有的尺寸——会话渲染器用于无人看到的行的换行。
const HEADLESS_SIZE: (u16, u16) = (100, 50);

impl Screen {
    /// 进入 raw mode，完成唯一一次启动读取（光标位置、图形能力、等待期间
    /// 键入的按键），然后切换到 alternate screen，把整个终端交给应用。
    ///
    /// 这里同步读取 stdin 是安全的，因为它运行在主线程上、在循环的
    /// `EventStream` 存在之前（不变量 1）。读取本身由 `read_startup` 完成；
    /// 本函数不另开 reader。
    pub fn init() -> io::Result<Self> {
        // 预先决定是否开启键盘增强，这样 panic hook 捕获到相同的答案，并且只
        // 在我们推送过时才弹出栈。
        let kbd_flags = !keyboard_enhancement_disabled(std::env::var(NO_KBD_ENV).ok().as_deref());
        install_panic_guard(kbd_flags);
        enable_raw_mode()?;
        // 从这里开始，每个可能失败的步骤都在 raw mode 开启的状态下运行，而当
        // init 本身失败时，调用方没有屏幕可以 `restore()`——一个裸的 `?` 会让
        // 父 shell 滞留在 raw mode 中（具体情形：DSR 光标查询超时）。在传播
        // 错误之前，先展开终端状态（panic hook 的清理逻辑，含 alt screen）。
        Self::init_raw(kbd_flags).inspect_err(|_| {
            if ALT_SCREEN_ACTIVE.swap(false, Ordering::SeqCst) {
                let _ = execute!(io::stdout(), DisableMouseCapture, LeaveAlternateScreen);
            }
            if kbd_flags {
                let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
            }
            let _ = execute!(io::stdout(), DisableBracketedPaste);
            let _ = disable_raw_mode();
            let _ = execute!(io::stdout(), Show);
            clear_reprint();
        })
    }

    /// [`init`] 的 raw-mode 部分——拆分出来，以便任何步骤失败时能回滚已经
    /// 设置的模式，而不是带着 raw mode 传播错误。这里不做光标锚定：全屏模式
    /// 不需要为 live region 腾行，启动读取只为图形回答和 type-ahead 服务。
    ///
    /// [`init`]: Screen::init
    fn init_raw(kbd_flags: bool) -> io::Result<Self> {
        let mut sink = CrosstermBackend::new(Target::Live(io::stdout()));
        // 环境声称该终端支持什么图形能力，在光标查询*之前*决定，以便那次读取
        // 可以携带环境无法回答的问题：在环境只能退回到 half-block 的情况下，
        // kitty 图形查询和 `XTVERSION` 会先于光标查询发出，终端按顺序返回答案
        // （`term::query`，`docs/ui/images.md`）。`ratatui_image` 自带的 stdio
        // 探测不可取——它会泄漏一个 reader 线程，在从不回应的终端上吞掉按键
        // （不变量 1，`images::Detection`）。
        let detection =
            (!images::images_disabled(std::env::var(images::IMAGES_ENV).ok().as_deref()))
                .then(images::Detection::from_env);
        // 唯一一次 stdin 读取：光标报告既是“终端还在”的确认，也是读取停止的
        // 哨兵；type-ahead 与图形回答都搭这次读取（不变量 1）。
        let replies = read_startup(
            detection
                .as_ref()
                .is_some_and(images::Detection::wants_query),
        )?;
        // 开启 bracketed paste，让真实粘贴作为单个 `Event::Paste` 到达（大段
        // 粘贴会折叠成 `[Pasted Content N chars]` 占位符——见
        // docs/input/paste.md），而不是一连串合成按键。和下面的键盘增强推送
        // 一样，这是一个没有回复的终端模式设置，因此不会增加 stdin reader。
        let _ = execute!(sink, EnableBracketedPaste);
        // 在光标查询*之后*（推送没有回复，因此不增加 stdin reader——不变量 1
        // 成立）且在 EventStream 存在之前推送 kitty 键盘增强标志。
        // `DISAMBIGUATE_ESCAPE_CODES` 能让终端把 Shift+Enter 报告为带修饰的
        // Enter，而不是裸的 `\r`；不支持它的终端会忽略该序列。我们有意*不*
        // 调用 crossterm 的 `supports_keyboard_enhancement()` 探测——它会在
        // 从不回应的终端上阻塞长达 2 秒。见 docs/input/shift-enter.md。
        if kbd_flags {
            let _ = execute!(
                sink,
                PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
            );
        }
        // 任何仍未检测出的情况都会退化为 unicode half-block，它们是普通单元格，
        // 完全不需要协议。
        let mut images = detection.map_or_else(ImageStore::disabled, |detection| {
            detection.into_store(&replies.graphics)
        });
        // 交互界面只有全屏一种（`docs/ui/full-screen.md`）：切换 alternate
        // screen、清空，并把整个终端作为画布。`ALT_SCREEN_ACTIVE` 在整个会话
        // 期间保持为 true，panic hook 和 [`restore`](Screen::restore) 据此离开。
        ALT_SCREEN_ACTIVE.store(true, Ordering::SeqCst);
        queue!(
            sink,
            Hide,
            EnterAlternateScreen,
            CrosstermClear(CrosstermClearType::All),
            EnableMouseCapture
        )?;
        Backend::flush(&mut sink)?;
        let size = sink.size()?;
        let canvas = Rect::new(0, 0, size.width, size.height);
        images.enter_screen(true);
        Ok(Self {
            sink,
            canvas,
            width_changed: false,
            overlay_prev: None,
            overlay_scratch: None,
            kbd_flags,
            links_enabled: !links::hyperlinks_disabled(
                std::env::var(links::HYPERLINKS_ENV).ok().as_deref(),
            ),
            images,
            early_keys: replies.typed,
            headless: false,
            screen_seat: None,
        })
    }

    /// 绘制一个整屏帧：调用方把屏幕的每个单元格合成到 `render` 中，`height`
    /// 是底部 live region 的高度（光标位置），并且该帧会与上一帧进行 diff。
    /// live region 上方的会话由
    /// [`draw_full_with_tail`](Screen::draw_full_with_tail) 绘制。
    fn draw_full(
        &mut self,
        height: u16,
        render: impl FnOnce(Rect, &mut Buffer),
        app: &App,
    ) -> io::Result<()> {
        if self.headless || self.canvas.width == 0 || self.canvas.height == 0 {
            return Ok(());
        }
        let height = height.clamp(1, self.canvas.height.max(1));
        // live region 从第 0 列开始，横跨整个屏幕；composer 的光标也按这个
        // 矩形定位，不再从侧栏那里让列。
        let live = Rect::new(
            0,
            self.canvas.height.saturating_sub(height),
            self.canvas.width,
            height,
        );
        let (x, y) = ui::cursor_position(live, app);
        let visible = ui::cursor_visible(app);
        let mut buf = self
            .overlay_scratch
            .take()
            .filter(|b| b.area == self.canvas)
            .map(|mut b| {
                b.reset();
                b
            })
            .unwrap_or_else(|| Buffer::empty(self.canvas));
        render(self.canvas, &mut buf);
        self.images.stamp(&mut buf);
        let paint = overlay_paint(self.overlay_prev.as_ref(), &buf);
        // 没有任何变化且光标已在正确位置：不发出任何内容，从而使终端上对静止屏幕的选择得以保留（overlay 重绘规则，`docs/ui/overlay-repaint.md`）。
        if matches!(paint, OverlayPaint::Unchanged) && self.screen_seat == Some((x, y, visible)) {
            self.overlay_scratch = Some(buf);
            return Ok(());
        }
        // 和所有绘图 harness 一样，绝不在每一帧都先隐藏再显示：可见的插入符只会被移动，隐藏的保持隐藏。隐藏是一种过渡，不是每帧的仪式（kitty 的 cursor trail 和 IME 的 preedit 都会对切换做出反应）。
        let was_visible = self.screen_seat.map(|(_, _, shown)| shown);
        queue!(self.sink, BeginSynchronizedUpdate)?;
        let drawn = match paint {
            OverlayPaint::Unchanged => Ok(()),
            OverlayPaint::Diff(updates) => self.emit_cells(updates.into_iter()),
            OverlayPaint::Full => {
                let width = self.canvas.width as usize;
                self.emit_cells(visible_cells(&buf.content, width, Position::new(0, 0)))
            }
        };
        let seated = self.sink.set_cursor_position(Position::new(x, y));
        let shown = if visible {
            if was_visible != Some(true) {
                queue!(self.sink, Show)
            } else {
                Ok(())
            }
        } else if was_visible != Some(false) {
            queue!(self.sink, Hide)
        } else {
            Ok(())
        };
        let ended = queue!(self.sink, EndSynchronizedUpdate);
        let painted = drawn
            .and(seated)
            .and(shown)
            .and(ended)
            .and_then(|()| Backend::flush(&mut self.sink));
        if painted.is_ok() {
            let baseline = self.overlay_prev.replace(buf);
            self.overlay_scratch = baseline;
            self.screen_seat = Some((x, y, visible));
        } else {
            self.overlay_prev = None;
            self.overlay_scratch = Some(buf);
            self.screen_seat = None;
        }
        painted
    }

    /// 带会话 `tail` 的整帧绘制：`tail` 的最后 `screen_height - live_height`
    /// 行绘制在顶部（跟随尾部），然后 `render` 在底部绘制 live region。
    pub fn draw_full_with_tail(
        &mut self,
        tail: &[Line<'static>],
        height: u16,
        scrollbar: &[crate::ui::ScrollbarCell],
        render: impl FnOnce(Rect, &mut Buffer),
        app: &App,
        frame: FramePaint,
    ) -> io::Result<()> {
        let FramePaint { jump, unseen } = frame;
        self.draw_full(
            height,
            move |area, buf| {
                let live_h = height.clamp(1, area.height.max(1)).min(area.height);
                let conv_h = area.height.saturating_sub(live_h);
                // 对话列用满屏幕宽度；滚动条贴着右缘。
                let bar_cols = crate::ui::SCROLLBAR_COLUMNS.min(area.width);
                let conv_w = area.width;
                let conv = Rect::new(area.x, area.y, conv_w.saturating_sub(bar_cols), conv_h);
                paint_tail(tail, conv, buf);
                if bar_cols > 0 && !scrollbar.is_empty() {
                    let bar = Rect::new(
                        area.x + conv_w.saturating_sub(bar_cols),
                        area.y,
                        bar_cols,
                        conv_h,
                    );
                    // 滚动条跟踪会话**窗口**；当固定的提示占据第一行时，窗口位于区域底部——因此滚动条从那里开始，而不是从区域顶部开始。
                    let bar_top =
                        conv_h.saturating_sub(u16::try_from(scrollbar.len()).unwrap_or(u16::MAX));
                    crate::ui::render_scrollbar(bar, buf, scrollbar, bar_top);
                }
                let live = Rect::new(area.x, area.y + conv_h, area.width, live_h);
                render(live, buf);
                // pi 的滚动到底提示条：当读者向上滚动时，会话最后一行上的一个条会说明如何返回底部。
                // 窗口只有一行时不画：那条提示会盖住这一行本身（4 行终端里冻结的状态行就只剩半句）。
                if jump && conv.height > 1 {
                    let hint = Rect::new(conv.x, conv.y + conv.height - 1, conv.width, 1);
                    ratatui::widgets::Paragraph::new(crate::ui::jump_hint_line(unseen))
                        .render(hint, buf);
                }
            },
            app,
        )
    }

    /// 完全没有终端的屏幕，用于 headless 运行（`docs/cli/headless.md`）：没有
    /// raw mode，没有光标查询，没有 reader——它服务的会话完整运行，而它本应
    /// 绘制的任何内容都不会被绘制。每个会写入的方法都立即返回。
    #[must_use]
    pub fn headless() -> Self {
        let (width, height) = HEADLESS_SIZE;
        Self {
            sink: CrosstermBackend::new(Target::Discard),
            canvas: Rect::new(0, 0, width, height),
            width_changed: false,
            overlay_prev: None,
            overlay_scratch: None,
            kbd_flags: false,
            links_enabled: false,
            images: ImageStore::disabled(),
            early_keys: Vec::new(),
            headless: true,
            screen_seat: None,
        }
    }

    /// 此屏幕背后是否没有终端（[`headless`](Self::headless)）。
    #[must_use]
    pub const fn is_headless(&self) -> bool {
        self.headless
    }

    /// 回合落定这种边缘事件的通知：BEL 与真出声两路一起。
    ///
    /// BEL（`\x07`）留给终端：kitty 在未聚焦标签上亮 `bell_on_tab` 标记。
    /// 真出声不依赖终端的铃声设置——kitty 的系统默认铃在本机实际无声，
    /// 所以 macOS 上另起一次性进程 `afplay` 播放系统提示音（见
    /// [`play_bell_sound`]）；代价是 kitty 若也开了音频铃可能双响，关掉
    /// kitty 的 `enable_audio_bell` 即可只留这一路。headless 无终端可响、
    /// 纯属浪费；`ZEROTH_NO_BELL` 是两路的总开关（按回合读一次足够，
    /// 因为这条路径每个回合至多走一次）。
    pub fn bell(&mut self) {
        if self.headless || std::env::var_os(NO_BELL_ENV).is_some() {
            return;
        }
        let _ = write!(self.sink, "\x07");
        let _ = Backend::flush(&mut self.sink);
        play_bell_sound();
    }

    /// [`init`] 的启动读取等待终端期间键入的按键，转换成循环的 `EventStream`
    /// 本会为它们读取的事件（`term::query::typed_events`）——只交付一次。读取
    /// 在光标报告处停止，因此这些内容出现在流读取到的任何内容之前。
    ///
    /// [`init`]: Screen::init
    pub fn take_typeahead(&mut self) -> Vec<Event> {
        query::typed_events(&std::mem::take(&mut self.early_keys))
    }

    /// 此终端在图片方面能做什么：是否能绘制图片、其单元格的像素尺寸，以及
    /// 协议名称——循环在启动时推入 [`crate::images::set_policy`] 的三项事实
    /// （`set_clock` 模式）。见 `docs/ui/images.md`。
    #[must_use]
    pub fn image_capability(&self) -> (bool, Option<images::FontSize>, Option<&'static str>) {
        (
            self.images.is_available(),
            self.images.font_size(),
            self.images.protocol_name(),
        )
    }

    /// 丢弃每一张已编码的图片，以便下一次绘制从文件重新编码。循环在
    /// `/settings` 改变图片几何时调用它。
    pub fn invalidate_images(&mut self) {
        self.images.invalidate();
    }

    /// 完整的终端区域，`(0, 0, width, height)`——全屏模式下它也是可绘制的
    /// 整个画布。
    #[must_use]
    pub const fn screen(&self) -> Rect {
        self.canvas
    }

    /// 记录新的终端尺寸。返回尺寸是否真的发生了变化——任何变化都会强制
    /// 下一帧整屏重绘（宽度变化还要求按新宽度重新换行会话尾部）。这里会丢弃
    /// diff 基线与光标座位，使下一次绘制发出每个发生变化的单元格。
    pub fn resized(&mut self, width: u16, height: u16) -> bool {
        // 尺寸没变就是**什么都没发生**：终端会为一些与布局无关的原因发 resize
        // （切回一个标签页、窗口重新显示、tmux 重新附着都会重报一次当前尺寸），
        // 而下面几行会作废 diff 基线——一次全屏重绘。重绘相同内容看起来就是
        // 屏幕一跳，而且是无效输出。尺寸相同的时候，跟踪的所有东西都仍然成立，
        // 直接返回。
        if (width, height) == (self.canvas.width, self.canvas.height) {
            self.width_changed = false;
            return false;
        }
        self.width_changed = width != self.canvas.width;
        self.canvas = Rect::new(0, 0, width, height);
        // 全屏帧的光标位置也是一个屏幕坐标。
        self.screen_seat = None;
        // 模拟器刚刚在我们下方重排了 alternate screen。仅靠 `overlay_paint`
        // 中的区域检查并不够：一连串 resize 可能合并成一帧（调度器的下限是
        // 8ms），因此净尺寸可能回到基线记录的那个尺寸，而终端在此期间裁剪并
        // 重新增长了 alternate screen——与那个基线进行 diff 会让腾出的行保持
        // 过时。无条件丢弃它，代价是一次完整重绘。
        self.overlay_prev = None;
        true
    }

    /// 上一次 [`resized`](Screen::resized) 是否改变了宽度——调用方据此决定
    /// 要不要重新换行会话尾部。高度变化不影响换行。
    #[must_use]
    pub const fn width_changed(&self) -> bool {
        self.width_changed
    }

    /// 打开一个页面替换式 overlay（工具输出、`/resume` picker、Ctrl+D）。
    /// 屏幕本来就归应用所有，因此不需要切换 alternate screen；丢弃 diff 基线
    /// 与光标座位，让下一帧 overlay 绘制每个单元格。调用方用
    /// [`draw_overlay`] 绘制，并且必须调用 [`exit_overlay`] 返回。
    ///
    /// [`exit_overlay`]: Screen::exit_overlay
    /// [`draw_overlay`]: Screen::draw_overlay
    pub fn enter_overlay(&mut self) -> io::Result<()> {
        if self.headless {
            return Ok(());
        }
        self.overlay_prev = None;
        self.screen_seat = None;
        Ok(())
    }

    /// 关闭页面替换式 overlay：丢弃帧基线，下一次整帧绘制会覆盖该页面。
    /// 没有屏幕切换可做——全屏会话从启动到 [`restore`](Screen::restore) 都
    /// 在 alternate screen 上。
    pub fn exit_overlay(&mut self) -> io::Result<()> {
        if self.headless {
            return Ok(());
        }
        self.overlay_prev = None;
        self.screen_seat = None;
        Ok(())
    }

    /// 把一个整屏 `render` 绘制到 alternate screen（用于工具输出 overlay）。
    ///
    /// **与上一帧进行 diff**（`overlay_paint`）：只有真正发生变化的单元格
    /// 到达终端，未变化的帧则完全不到达——没有单元格，也没有同步更新或光标
    /// 移动转义，因此静止页面在传输线上是静默的。这种静默让用户能在**回合
    /// 流式传输期间**在 Ctrl+O / Ctrl+D 视图中选择并复制文本：当鼠标选择下方
    /// 的单元格被重写时，终端会丢弃选择（`docs/ui/overlay-repaint.md`）。
    ///
    /// 没有基线时——[`enter_overlay`] 之后的第一帧、resize 后，或中途失败的
    /// 写入之后——它会退回到绘制屏幕的每个单元格，因此空行会被清空，帧之间
    /// 无需单独清除。
    ///
    /// [`enter_overlay`]: Screen::enter_overlay
    pub fn draw_overlay(&mut self, render: impl FnOnce(Rect, &mut Buffer)) -> io::Result<()> {
        if self.headless {
            return Ok(());
        }
        if self.canvas.width == 0 || self.canvas.height == 0 {
            return Ok(());
        }
        let mut buf = Buffer::empty(self.canvas);
        render(self.canvas, &mut buf);
        // 在 diff 之前打戳记，使基线也描述图片，静止页面保持静默（`docs/ui/images.md`，`docs/ui/overlay-repaint.md`）。
        self.images.stamp(&mut buf);
        let paint = overlay_paint(self.overlay_prev.as_ref(), &buf);
        // 没有任何移动：什么都不要发出。没有单元格，没有同步更新括号，没有
        // 光标移动——关键在于，终端的这个页面上持有选择时，完全看不到任何
        // 写入。
        if matches!(paint, OverlayPaint::Unchanged) {
            return Ok(());
        }
        // 隐藏光标的策略位置：紧挨帧的最后一个字形之后——结尾的
        // `q/esc/… to quit` 提示（见下文）。
        let (seat_x, seat_y) = ui::overlay_cursor_seat(&buf);
        // 原子帧：overlay 一次性替换，因此滚动它绝不会撕裂。
        queue!(self.sink, BeginSynchronizedUpdate)?;
        // 绘制 overlay 期间保持光标隐藏——overlay 从不重新显示它；
        // [`exit_overlay`] 之后的整帧绘制会把它重新安置到提示处。
        //
        // [`exit_overlay`]: Screen::exit_overlay
        queue!(self.sink, Hide)?;
        let drawn = match paint {
            OverlayPaint::Diff(updates) => self.emit_cells(updates.into_iter()),
            // 屏幕上没有可比较的帧：每个可见单元格都会发出，但减去宽字形阴影。
            _ => {
                let width = self.canvas.width as usize;
                self.emit_cells(visible_cells(&buf.content, width, Position::new(0, 0)))
            }
        };
        // 把（隐藏的）光标安置在 overlay 最后文本的末尾——即结尾的
        // `q/esc/… to quit` 提示（[`ui::overlay_cursor_seat`]）——而不是把它
        // 留在单元格绘制结束的任何位置（空白的右下角）。隐藏让它不可见，但
        // 带光标移动动画的终端仍会朝位置动画，因此过去打开 Ctrl+O / Ctrl+D
        // 会让动画拖向虚无；现在它落在提示上。
        let seated = self.sink.set_cursor_position(Position::new(seat_x, seat_y));
        let ended = queue!(self.sink, EndSynchronizedUpdate);
        let painted = drawn
            .and(seated)
            .and(ended)
            .and_then(|()| Backend::flush(&mut self.sink));
        // 保留此帧作为下一帧的基线——但仅当它完整落地时。中途失败的写入会让
        // alternate screen 处于任何 buffer 都无法描述的状态，因此丢弃基线，
        // 让下一帧完整重绘，而不是与虚构内容进行 diff。
        self.overlay_prev = painted.is_ok().then_some(buf);
        painted
    }

    /// 离开 raw mode、离开 alternate screen，并恢复启动前的终端模式：shell
    /// 自己的屏幕（和光标）完全回到启动前的状态。panic hook 走同样的清理。
    ///
    /// 全屏会话从 [`init`](Screen::init) 到此处都停留在 alternate screen 上，
    /// 因此这里只做一次切换，不进行任何主屏幕光标放置。
    pub fn restore(&mut self) -> io::Result<()> {
        if self.headless {
            return Ok(());
        }
        if ALT_SCREEN_ACTIVE.swap(false, Ordering::SeqCst) {
            let _ = execute!(self.sink, DisableMouseCapture, LeaveAlternateScreen);
        }
        // 弹出我们在 `init` 中推送的键盘增强标志（仍在 raw mode 中），使父
        // shell 不会继承增强的按键报告。
        if self.kbd_flags {
            let _ = execute!(self.sink, PopKeyboardEnhancementFlags);
        }
        // 关闭 bracketed paste（仍在 raw mode 中），使父 shell 不会继承它。
        let _ = execute!(self.sink, DisableBracketedPaste);
        let _ = execute!(self.sink, Show);
        let _ = disable_raw_mode();
        // 模式已恢复；清除驱动程序的瞬态 PENDIN，使对 `stty -g` 做快照的
        // 调用方看到它之前完全相同的状态。
        clear_reprint();
        Backend::flush(&mut self.sink)
    }

    /// 把单元格发送到 sink，用 OSC 8 超链接转义括起带链接标记的连续段，以便
    /// 换行的 URL 能完整打开（`docs/ui/links.md`）。这是**每个**写单元格路径
    /// 都要经过的唯一收口点——整帧 diff/full 绘制（[`draw_full`]）和 overlay
    /// 绘制（[`draw_overlay`]）——因此链接在其单元格被绘制的任何地方都保持
    /// 可点击，并且 id 载体在终端可能把它显示为真实下划线颜色之前*总是*被
    /// 剥离（`visible_cells` 规则：漏掉一条路径就会让该 bug 只在该视图中
    /// 存活）。未标记的连续段原样通过。
    ///
    /// [`draw_full`]: Screen::draw_full
    /// [`draw_overlay`]: Screen::draw_overlay
    fn emit_cells<'a>(
        &mut self,
        content: impl Iterator<Item = (u16, u16, &'a Cell)>,
    ) -> io::Result<()> {
        let mut run: Vec<(u16, u16, &'a Cell)> = Vec::new();
        let mut run_id: Option<u32> = None;
        for item in content {
            let id = links::carrier_id(item.2.underline_color);
            if id != run_id {
                self.emit_run(&run, run_id)?;
                run.clear();
                run_id = id;
            }
            // 携带图形协议完整转义序列的单元格（`ForcedWidth`——屏幕上占一列，传输线上有数百字节；`docs/ui/images.md`）可能把光标留在任何位置：sixel 放置会先逐行清除其区域，而 sink 只会重新定位与前一个不相邻的单元格。因此连续段会在这个 blob *之后*结束，下一个单元格开始一次新的 `draw`——它总是以光标移动开始。
            let blob = matches!(item.2.diff_option, CellDiffOption::ForcedWidth(_));
            run.push(item);
            if blob {
                self.emit_run(&run, run_id)?;
                run.clear();
            }
        }
        self.emit_run(&run, run_id)
    }

    /// [`emit_cells`] 的一个分组连续段：普通连续段直接发送到 sink（不复制）；带标记的连续段中的单元格会在 [`links::osc8_open`]/[`links::OSC8_CLOSE`] 对之间重新发送，并清除载体。每个终端中，超链接按打印的单元格附加，因此重新绘制链接的任意子集（diff 路径）只会重新链接那些单元格，其余单元格保留自己的链接。关闭超链接时——环境门控，或此进程从未驻留过的 id——剥离仍会发生；只是跳过转义序列。
    ///
    /// [`emit_cells`]: Screen::emit_cells
    fn emit_run(&mut self, run: &[(u16, u16, &Cell)], id: Option<u32>) -> io::Result<()> {
        if run.is_empty() {
            return Ok(());
        }
        let Some(id) = id else {
            return self.sink.draw(run.iter().copied());
        };
        let url = links::link_url(id).filter(|_| self.links_enabled);
        if let Some(url) = &url {
            write!(self.sink, "{}", links::osc8_open(id, url))?;
        }
        let cleaned: Vec<Cell> = run
            .iter()
            .map(|(_, _, cell)| {
                let mut cell = (*cell).clone();
                cell.underline_color = Color::Reset;
                cell
            })
            .collect();
        self.sink.draw(
            run.iter()
                .zip(&cleaned)
                .map(|(&(x, y, _), cell)| (x, y, cell)),
        )?;
        if url.is_some() {
            write!(self.sink, "{}", links::OSC8_CLOSE)?;
        }
        Ok(())
    }
}

/// 把 `lines` 的最后几行绘制到 `area`——拥有屏幕模式的跟随尾部会话窗口。这些行已经按宽度换行；`Paragraph` 原样绘制它们，并让剩余单元格保持空白。
fn paint_tail(lines: &[Line<'static>], area: Rect, buf: &mut Buffer) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let start = lines.len().saturating_sub(usize::from(area.height));
    if start == lines.len() {
        return;
    }
    Paragraph::new(lines[start..].to_vec()).render(area, buf);
    // 工具构建器放在其 span 上的卡片底色只覆盖文本；在这里的 buffer 上把它填充到整行（并绘制强调轨道），使工具详情读起来像卡片，而不是文字阴影。
    crate::ui::paint_card_backgrounds(&lines[start..], area, buf);
}

/// 给定上一帧（`baseline`）和正在绘制的帧（`next`），一个整屏帧需要写入
/// 什么。
///
/// 全屏会话始终占用 alternate screen，因此每个 tick 都走同一条 diff 路径
/// （[`Screen::draw_full`] 和 [`Screen::draw_overlay`] 共用）。过去帧在**每
/// 一**次绘制时都完整重绘，而回合在下面流式传输时循环每秒最多调度 120 次
/// （每个回复事件都会请求一次）。当鼠标选择内部的单元格被**写入**时（而不是
/// 其内容变化时），终端会丢弃进行中的选择——因此以那种频率重新发送相同的
/// 屏幕会让文本实际上无法选择：回合结束前，无法从 Ctrl+O / Ctrl+D 复制任何
/// 内容。Ctrl+D 是最明显的例子，其 `ContextSig` 忽略了流式长度，因此它重绘
/// 的页面每次都是字节完全相同的。
///
/// 因此有了 [`Unchanged`]，它在 [`Screen::draw_overlay`] 触碰 sink 之前就将
/// 其短路：没有一个单元格，也没有同步更新或光标位置转义。当屏幕上没有可比较
/// 的帧时——没有记录（[`Screen::enter_overlay`] 刚丢弃基线），或几何不再匹配
/// （`Buffer::diff` 需要相同区域）——答案就是 [`Full`] 绘制。
///
/// 这是纯函数，因此该决定有单元测试，而周围的终端 I/O 仅由 smoke 覆盖。
/// diff 来自 [`Buffer::diff`]，[`visible_cells`] 的宽字形和 VS16 处理也取自
/// 那里，因此部分重绘不会撕裂完整绘制能正确处理的表格。
/// 见 `docs/ui/overlay-repaint.md`。
///
/// [`Unchanged`]: OverlayPaint::Unchanged
/// [`Full`]: OverlayPaint::Full
fn overlay_paint<'a>(baseline: Option<&Buffer>, next: &'a Buffer) -> OverlayPaint<'a> {
    match baseline {
        Some(baseline) if baseline.area == next.area => {
            let updates = changed_cells(baseline, next);
            if updates.is_empty() {
                OverlayPaint::Unchanged
            } else {
                OverlayPaint::Diff(updates)
            }
        }
        _ => OverlayPaint::Full,
    }
}

/// [`overlay_paint`] 的裁决：overlay 帧中有多少内容会到达终端。
enum OverlayPaint<'a> {
    /// 与 alternate screen 上已有的帧相同——什么都不写，从而鼠标选择得以保留。
    Unchanged,
    /// 只有这些单元格与屏幕上的帧不同。
    Diff(Vec<(u16, u16, &'a Cell)>),
    /// 屏幕上没有可比较的帧——发出每个可见单元格（[`visible_cells`]）。
    Full,
}

/// 感知宽字形地对 `baseline` -> `next` 进行 diff：
/// - 绝不发出 `next` 中宽字形的尾部阴影列（除非它携带 VS16 `\u{FE0F}`，某些终端会把它渲染为窄字形）。
/// - 每当 `baseline` 中的宽字形被覆盖/擦除时，擦除它在 `baseline` 中覆盖的每个尾部列，且该列在 `next` 中未被宽字形覆盖——`ratatui::Buffer::set_stringn` 会把阴影单元格重置为 `bg = Reset`，否则 `Buffer::diff` 会跳过它们，并在终端上留下过时的背景条（例如 `user_bg`）。
fn changed_cells<'a>(baseline: &Buffer, next: &'a Buffer) -> Vec<(u16, u16, &'a Cell)> {
    let area = next.area;
    let max_x = area.x + area.width;
    let mut updates = Vec::new();
    for y in area.y..area.y + area.height {
        let mut x = area.x;
        let mut prev_shadow_until = area.x;
        while x < max_x {
            let nc = &next[(x, y)];
            if matches!(nc.diff_option, CellDiffOption::Skip) {
                x += 1;
                continue;
            }
            let pc = &baseline[(x, y)];
            let nw = nc.cell_width();
            let wide_next = nw > 1 && !nc.symbol().contains('\u{FE0F}');
            let step_end = if wide_next {
                (x + nw).min(max_x)
            } else {
                x + 1
            };
            let changed = nc != pc;
            if changed || x < prev_shadow_until {
                updates.push((x, y, nc));
            }
            for px in x..step_end {
                let pcell = &baseline[(px, y)];
                let pw = pcell.cell_width();
                if pw > 1 && (px > x || changed) {
                    prev_shadow_until = prev_shadow_until.max((px + pw).min(max_x));
                }
            }
            x = step_end;
        }
    }
    updates
}

/// 渲染后 buffer 中真正应到达终端的单元格：每个 `width` 列行的单元格，位于
/// 其 `origin` 偏移坐标处，**减去被前面宽字形阴影遮挡的单元格**——即
/// `Buffer::set_stringn` 在 emoji/CJK 簇之后重置的空白延续单元格（一个字形的
/// `cell_width - 1` 个跟随者）。
///
/// 发出被阴影遮挡的单元格会在字形之后一列打印其 `" "`（终端的光标已经前进了
/// 字形的完整宽度），使该行其余部分每个宽字形向右偏移一列——这会让每个行尾
/// 的 `│` 错位，并把全宽表格行推到终端边缘之外（`docs/ui/table-streaming.md`）。
/// 跳过它们与 ratatui 自己的 `Buffer::diff` 一致：sink 的位置检查随后会在间隙
/// 上发出绝对的 `MoveTo`，因此下一个字形无论终端实际把该簇画得多宽，都会落在
/// 其真实列上。宽度来自 ratatui 自己的 [`CellWidth`]——即 `set_stringn` 用来
/// 保留阴影的相同度量——因此保留和跳过绝不会不一致。
///
/// 一个有针对性的例外，移植自 `Buffer::diff` 的 VS16 变通方案：终端对 emoji
/// **呈现序列**（`…\u{FE0F}`）的宽度意见不一，因此在把它画窄的终端上，被跳过
/// 的阴影可能会让过时的屏幕内容在字形旁边保持可见。对于带 VS16 的宽单元格，
/// 阴影单元格会*先*发出（擦除字形可能未覆盖的内容——sink 会绝对定位它们），
/// 然后才绘制字形本身，且字形最后绘制。
///
/// 由**所有**整单元格绘制路径共享——[`Screen::draw_full`]（整帧 diff/full）
/// 和 [`Screen::draw_overlay`]（transcript、`/resume` picker 和 Ctrl+D context
/// region）。漏掉其中任何一条，撕裂就会只在该视图中存活，因此 `smoke.sh` 的
/// Phase 41 现在会同时检查主面板和 Ctrl+O overlay。
fn visible_cells(
    cells: &[Cell],
    width: usize,
    origin: Position,
) -> impl Iterator<Item = (u16, u16, &Cell)> {
    let width = width.max(1);
    let at = move |i: usize| {
        (
            origin.x + (i % width) as u16,
            origin.y + (i / width) as u16,
            &cells[i],
        )
    };
    let mut i = 0usize;
    let mut queued: VecDeque<usize> = VecDeque::new(); // 发出顺序，按索引
    std::iter::from_fn(move || {
        loop {
            if let Some(j) = queued.pop_front() {
                return Some(at(j));
            }
            if i >= cells.len() {
                return None;
            }
            let cell = &cells[i];
            // 被图形协议覆盖的单元格绝不能写入：转义已经绘制了那些列，在其上写一个空格会在图片中打出一个洞（`docs/ui/images.md`）。`Buffer::diff` 自己会遵守这一点，因此只有直接发送路径需要它。
            if matches!(cell.diff_option, CellDiffOption::Skip) {
                i += 1;
                continue;
            }
            let col = i % width;
            // 使用 `Cell::cell_width`，绝不要用 `cell.symbol().cell_width()`：图像单元格的 symbol 是整个转义序列，作为文本有数百字节宽，而屏幕上恰好只有一列，只有 `Cell` 实现会遵守说明这一点的 `ForcedWidth`。
            let shadow = (cell.cell_width() as usize)
                .saturating_sub(1)
                .min(width - 1 - col);
            if shadow > 0 && cell.symbol().contains('\u{FE0F}') {
                queued.extend(i + 1..=i + shadow); // 先擦除阴影……
            }
            queued.push_back(i); // ……然后才是字形本身（或单独的单元格）
            i += 1 + shadow;
        }
    })
}

/// 终端当前是否停留在 alternate screen。全屏会话从 [`Screen::init`] 进入后
/// 一直停留在上面，直到 [`Screen::restore`]；panic hook 也会读取它，因此
/// 从未到达 `restore` 的退出路径（panic、循环错误、stdin 关闭）不会把 shell
/// 搁浅在 alt screen 中（主屏幕在 `reset` 之前不可见）。
///
/// [`Screen::init`]: Screen::init
/// [`Screen::restore`]: Screen::restore
static ALT_SCREEN_ACTIVE: AtomicBool = AtomicBool::new(false);

/// 链接一个 hook，在默认 panic 处理器运行前离开 raw mode、离开 alternate
/// screen 并显示光标，这样 panic 就不会让终端滞留在 raw mode 或 alt screen
/// 中。它还会关闭 bracketed paste，并且——当 `kbd_flags` 为真（即
/// [`init`](Screen::init) 推送了标志）时——弹出键盘增强栈。
fn install_panic_guard(kbd_flags: bool) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // 先离开 alternate screen：下面的重置假定主屏幕（kitty 每个屏幕缓冲区
        // 保留独立的键盘增强栈，而 `init` 推送到主屏幕的那个栈上），并且 panic
        // 消息本身必须落在用户能读到的地方。
        if ALT_SCREEN_ACTIVE.swap(false, Ordering::SeqCst) {
            let _ = execute!(io::stdout(), DisableMouseCapture, LeaveAlternateScreen);
        }
        if kbd_flags {
            let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
        }
        let _ = execute!(io::stdout(), DisableBracketedPaste);
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), Show);
        clear_reprint();
        previous(info);
    }));
}

/// 环境逃生开关：在 kitty 协议行为异常的终端上，把此变量设为真值以保持键盘增强**关闭**。见 `docs/input/shift-enter.md`。
const NO_KBD_ENV: &str = "ZEROTH_DISABLE_KEYBOARD_ENHANCEMENT";

/// 设置它则回合结束既不向终端发 BEL、也不播放提示音（见 [`Screen::bell`]）。
const NO_BELL_ENV: &str = "ZEROTH_NO_BELL";

/// 覆盖提示音文件路径：设为音效文件路径（如 `/System/Library/Sounds/Glass.aiff`）
/// 换声音，设为 `none` 只关进程出声这一路、保留 BEL 的标签标记（见 [`play_bell_sound`]）。
/// 只有 macOS 的 [`play_bell_sound`] 读它；其它平台上它是死代码，
/// 按平台门起来，免得 Linux 构建被 `-D warnings` 绊住。
#[cfg(target_os = "macos")]
const BELL_SOUND_ENV: &str = "ZEROTH_BELL_SOUND";

/// 默认提示音：macOS 系统自带短音，音量跟随系统。
#[cfg(target_os = "macos")]
const DEFAULT_BELL_SOUND: &str = "/System/Library/Sounds/Ping.aiff";

/// 以一次性子进程播放一记提示音，不等它播完就返回。
///
/// afplay 是 macOS 自带工具；spawn 后丢弃句柄，进程自己播完即退。
/// 失败（找不到文件等）直接失败，日志只会添噪音。
#[cfg(target_os = "macos")]
fn play_bell_sound() {
    use std::process::{Command, Stdio};

    let sound = std::env::var(BELL_SOUND_ENV).unwrap_or_else(|_| DEFAULT_BELL_SOUND.to_owned());
    if sound == "none" {
        return;
    }
    let _ = Command::new("afplay")
        .arg(&sound)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

/// 非 macOS 平台暂无进程出声，只靠 BEL 的终端呈现。
#[cfg(not(target_os = "macos"))]
fn play_bell_sound() {}

/// 启动读取在放弃前等待光标报告的时间——crossterm 自己的 `position()` 拥有的预算，本次读取取代了它。
const REPLY_WAIT: Duration = Duration::from_secs(2);

/// 终端的输入侧，以 crossterm 找到它的方式找到：如果 stdin 是 tty 则用 stdin，否则用控制终端——即循环的 `EventStream` 随后要读取的描述符。
enum Tty {
    Stdin(io::Stdin),
    Device(std::fs::File),
}

impl Tty {
    fn open() -> io::Result<Self> {
        let stdin = io::stdin();
        if rustix::termios::isatty(&stdin) {
            Ok(Self::Stdin(stdin))
        } else {
            std::fs::File::options()
                .read(true)
                .write(true)
                .open("/dev/tty")
                .map(Self::Device)
        }
    }
}

impl AsFd for Tty {
    fn as_fd(&self) -> BorrowedFd<'_> {
        match self {
            Self::Stdin(stdin) => stdin.as_fd(),
            Self::Device(file) => file.as_fd(),
        }
    }
}

/// 在 raw mode 结束后清除行规程的瞬态 `PENDIN`。
///
/// crossterm 会精确恢复 [`enable_raw_mode`] 保存的 termios，但在 macOS 上，规范输入恢复时驱动程序会置起 `PENDIN`（“输入待重新打印”）——即使没有任何排队内容。`stty -g` 会把它报告为模式改变，这违背了启动失败时终端保持原样的承诺（`docs/cli/headless.md`）。该位只请求重新打印待处理输入，而正在退出的进程没有什么可丢失的；清除它是尽力而为，因此无法重新打开的终端绝不会把成功的恢复变成错误。
fn clear_reprint() {
    let Ok(tty) = Tty::open() else { return };
    let Ok(mut termios) = rustix::termios::tcgetattr(&tty) else {
        return;
    };
    if termios
        .local_modes
        .contains(rustix::termios::LocalModes::PENDIN)
    {
        termios
            .local_modes
            .remove(rustix::termios::LocalModes::PENDIN);
        // macOS 会保持 PENDIN 置位，直到输入队列被处理：普通的 `tcsetattr` 会重新置起它。FIONREAD 会处理队列而不消耗一个字节，因此先请求计数（并忽略它），然后写回清除后的标志；TCSANOW 即使在此之后也会重新置起 PENDIN，TCSADRAIN 则不会。
        let _ = rustix::io::ioctl_fionread(&tty);
        let _ = rustix::termios::tcsetattr(&tty, OptionalActions::Drain, &termios);
    }
}

/// 发送启动查询并读取终端的回答——这是循环的 `EventStream` 存在之前唯一的一次 stdin 读取（不变量 1），在 raw mode 中。`graphics` 会在光标查询之前加入 kitty 图形查询和 `XTVERSION`（`term::query`）。
///
/// 它**一次读取一个字节**，因此会停在光标报告的最后一个字节：用户在此之后键入的任何内容仍未读取，`EventStream` 会用 crossterm 的完整解析器接收它。在此之前键入的内容位于回答的 `typed` 中，供循环重放。
fn read_startup(graphics: bool) -> io::Result<query::StartupReplies> {
    let tty = Tty::open()?;
    // raw mode 的读取会阻塞直到有字节到达（VMIN 1，VTIME 0）。改为给每次读取十分之一秒，这样在终端没有任何响应时也能检查截止时间——这是 POSIX 自己的读取超时，它在 macOS tty 上有效，而 `poll` 不行。`Now` 会在不丢弃已排队输入的情况下应用它，而这些输入就是 type-ahead。
    let raw = rustix::termios::tcgetattr(&tty)?;
    let mut timed = raw.clone();
    timed.special_codes[SpecialCodeIndex::VMIN] = 0;
    timed.special_codes[SpecialCodeIndex::VTIME] = 1;
    rustix::termios::tcsetattr(&tty, OptionalActions::Now, &timed)?;
    let replies = gather_replies(&tty, graphics);
    // 无论读取结果如何，都恢复到 raw mode 自己的读取方式。
    let restored = rustix::termios::tcsetattr(&tty, OptionalActions::Now, &raw);
    let replies = replies?;
    restored?;
    Ok(replies)
}

/// [`read_startup`] 的写入和读取循环。
fn gather_replies(tty: &Tty, graphics: bool) -> io::Result<query::StartupReplies> {
    let mut stdout = io::stdout();
    stdout.write_all(query::startup_query(graphics).as_bytes())?;
    stdout.flush()?;
    let deadline = Instant::now() + REPLY_WAIT;
    let mut scanner = query::ReplyScanner::new();
    let mut byte = [0u8; 1];
    while Instant::now() < deadline {
        match rustix::io::read(tty, &mut byte[..]) {
            // `0` 表示十分之一秒内什么都没有（VTIME）。
            Ok(1) if scanner.push(byte[0]) => break,
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(err) => return Err(err.into()),
        }
    }
    scanner.into_replies().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::TimedOut,
            "The cursor position could not be read within a normal duration",
        )
    })
}

/// 给定 [`NO_KBD_ENV`] 的值，是否应让键盘增强保持**关闭**。真值（`1`/`true`/`yes`，不区分大小写，忽略首尾空白）会禁用它；其他任何值——包括未设置（`None`）——都会让它保持启用。这是纯函数，因此有单元测试，而周围的终端 I/O 仅由 smoke 覆盖。
fn keyboard_enhancement_disabled(value: Option<&str>) -> bool {
    matches!(
        value.map(|v| v.trim().to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes")
    )
}

#[cfg(test)]
mod tests;
