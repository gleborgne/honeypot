//! Lucide icons of the gpui-kit asset bundle, and the buttons that carry them.
//!
//! One small seam on purpose: when a shared icon component lands in `components`, only this file
//! changes. Never a unicode glyph as an icon.

use gpui_kit::component::Icon;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;

use crate::components::{BtnKind, button_frame};
use crate::theme::{self, c};

/// The Lucide icons the app uses (file names of `gpui-kit-assets/assets/icons`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconName {
    Plus,
    Trash,
    FolderOpen,
    GitBranch,
    Form,
    Code,
    Save,
    RefreshCw,
    TriangleAlert,
    CircleCheck,
    ExternalLink,
    ShieldCheck,
    Bot,
    FileText,
    ArrowLeft,
    Settings,
    Check,
}

impl IconName {
    fn path(self) -> &'static str {
        match self {
            Self::Plus => "icons/plus.svg",
            Self::Trash => "icons/trash.svg",
            Self::FolderOpen => "icons/folder-open.svg",
            Self::GitBranch => "icons/git-branch.svg",
            Self::Form => "icons/form.svg",
            Self::Code => "icons/code.svg",
            Self::Save => "icons/save.svg",
            Self::RefreshCw => "icons/refresh-cw.svg",
            Self::TriangleAlert => "icons/triangle-alert.svg",
            Self::CircleCheck => "icons/circle-check.svg",
            Self::ExternalLink => "icons/external-link.svg",
            Self::ShieldCheck => "icons/shield-check.svg",
            Self::Bot => "icons/bot.svg",
            Self::FileText => "icons/file-text.svg",
            Self::ArrowLeft => "icons/arrow-left.svg",
            Self::Settings => "icons/settings.svg",
            Self::Check => "icons/check.svg",
        }
    }
}

/// An icon, 16 px, in the current text color unless the caller sets one.
pub fn icon(name: IconName) -> Icon {
    Icon::default().path(name.path()).size(px(16.))
}

/// A square button with only an icon. `label` is its tooltip (and what it does, in words).
pub fn icon_button(
    id: impl Into<ElementId>,
    name: IconName,
    label: SharedString,
    kind: BtnKind,
) -> Stateful<Div> {
    let color = match kind {
        BtnKind::Danger => theme::DANGER,
        _ => theme::TEXT_STRONG_MUTED,
    };
    button_frame(id, kind)
        .px_0()
        .w(px(32.))
        .child(icon(name).text_color(c(color)))
        .tooltip(move |window, cx| Tooltip::new(label.clone()).build(window, cx))
}

/// A button with an icon before its label.
pub fn icon_label_button(
    id: impl Into<ElementId>,
    name: IconName,
    label: impl Into<SharedString>,
    kind: BtnKind,
) -> Stateful<Div> {
    button_frame(id, kind)
        .gap_1p5()
        .child(icon(name).size(px(14.)))
        .child(label.into())
}

/// A button shown but not usable (an action in progress, or not possible yet).
pub fn disabled(button: Stateful<Div>) -> Stateful<Div> {
    button.opacity(0.45).cursor_default()
}
