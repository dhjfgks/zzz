//! 会话的屏幕借用：交互只有全屏，`-p` 通过同一屏幕的无屏输出端运行。

use std::io;
use std::ops::{Deref, DerefMut};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::text::Line;
use zeroth::app::App;
use zeroth::term::Screen as TerminalScreen;
use zeroth::ui::ScrollbarCell;

/// 会话借用的终端；不再保存或分派 viewport 模式。
pub(crate) struct Screen<'t> {
    viewport: &'t mut TerminalScreen,
}

impl<'t> Screen<'t> {
    pub(crate) fn new(viewport: &'t mut TerminalScreen) -> Self {
        Self { viewport }
    }

    /// 无屏运行不消费鼠标事件。
    pub(crate) const fn accepts_pointer(&self) -> bool {
        !self.viewport.is_headless()
    }

    /// 对话窗口和实时区域只通过这一条整帧路径绘制。
    pub(crate) fn draw_frame(
        &mut self,
        tail: &[Line<'static>],
        height: u16,
        scrollbar: &[ScrollbarCell],
        render: impl FnOnce(Rect, &mut Buffer),
        app: &App,
        paint: zeroth::term::FramePaint,
    ) -> io::Result<()> {
        self.viewport
            .draw_full_with_tail(tail, height, scrollbar, render, app, paint)
    }
}

impl Deref for Screen<'_> {
    type Target = TerminalScreen;

    fn deref(&self) -> &Self::Target {
        self.viewport
    }
}

impl DerefMut for Screen<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.viewport
    }
}
