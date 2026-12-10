//! `/usage` 页：启动以来的 token 与缓存累计（`docs/ui/usage.md`）。
//!
//! 页面没有可选行——数字直接从 [`App::usage_since_launch`] 派生，每帧重读，
//! 所以不存在第二份要同步的状态。它和 `/context` 一样替换输入框、不占
//! overlay，回合中途也能打开。

use super::*;

/// `/usage` 页的状态：页面没有可选项，因此它只是一个“开着”的标记。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct UsagePage;

impl App {
    /// 打开 `/usage`：先关掉共用输入区的条带与页面，再落下标记。
    pub fn open_usage(&mut self) {
        self.shortcuts_open = false;
        self.command_menu = None;
        self.overlays.file_search = None;
        self.overlays.skill_picker = None;
        self.composer.backtrack = Backtrack::default();
        self.menus.usage_page = Some(UsagePage);
    }

    /// 关闭页面（Esc / Ctrl+C），把输入框还回去；数字没有可回收的状态。
    pub fn close_usage(&mut self) {
        self.menus.usage_page = None;
    }

    /// `/usage` 打开时的按键：Esc / Ctrl+C 关闭；Ctrl+O / Ctrl+D 放行给两个
    /// 只读覆盖层（与 `/context` 同一规则，页面在它们后面等着）。其余键
    /// 不做事——页面没有可选项，也没有文本字段。
    pub(super) fn on_key_usage(&mut self, key: KeyEvent) -> Action {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.close_usage();
            return Action::CloseUsage;
        }
        if let Some(action) = self.on_key_overlay_toggle(key) {
            return action;
        }
        if key.code == KeyCode::Esc {
            self.close_usage();
            return Action::CloseUsage;
        }
        Action::None
    }
}
