//! The banners across an editor (conflict, unsaved changes) and its quiet lines.

use gpui_kit::*;

use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

/// A banner across the editor: an icon, a title, a sentence, and its buttons.
pub fn banner(
    glyph: AppIcon,
    tone: theme::Color,
    bg: theme::Color,
    title: SharedString,
    body: SharedString,
    actions: Vec<AnyElement>,
) -> Div {
    div()
        .flex()
        .items_start()
        .gap_3()
        .p_3()
        .rounded(theme::radius())
        .bg(c(bg))
        .border_1()
        .border_color(c(tone))
        .child(div().pt(px(2.)).child(icon_colored(glyph, ICON, tone)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(
                    div()
                        .text_size(theme::text_secondary())
                        .text_color(c(theme::TEXT_STRONG_MUTED))
                        .child(body),
                )
                .child(div().flex().flex_wrap().gap_2().pt_1().children(actions)),
        )
}

/// One quiet line under the tabs (what the form cannot show, comments rewritten…).
pub fn quiet_line(text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_start()
        .gap_1p5()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        // On the middle of the first line when the text takes several.
        .child(icon(AppIcon::Info, ICON_SMALL).flex_none().mt(px(2.)))
        .child(div().flex_1().min_w_0().child(text.into()))
}

/// The list of chips the screen shows a long text as, the conflict banner of both editors.
pub fn conflict_banner(
    gone: bool,
    on_reload: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    on_overwrite: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let (title, body, overwrite) = if gone {
        (
            tr("ui.catalog.conflict.gone_title"),
            tr("ui.catalog.conflict.gone_body"),
            tr("ui.catalog.conflict.recreate"),
        )
    } else {
        (
            tr("ui.catalog.conflict.title"),
            tr("ui.catalog.conflict.body"),
            tr("ui.catalog.conflict.overwrite"),
        )
    };
    banner(
        AppIcon::Failure,
        theme::DANGER,
        theme::DANGER_BG,
        title,
        body,
        vec![
            button(
                "catalog-conflict-reload",
                tr("ui.catalog.conflict.reload"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |this, _, window, cx| on_reload(this, window, cx)))
            .into_any_element(),
            button("catalog-conflict-overwrite", overwrite, BtnKind::Danger)
                .on_click(cx.listener(move |this, _, window, cx| on_overwrite(this, window, cx)))
                .into_any_element(),
        ],
    )
}

/// What waits behind the unsaved-changes banner.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    /// Open this file instead.
    Open(String),
    /// Drop the changes of the open file.
    Discard,
    /// Open the "new" dialog.
    New,
}

pub fn pending_banner(
    name: &str,
    pending: &Pending,
    on_discard: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    on_keep: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let go = match pending {
        Pending::Open(_) | Pending::New => tr("ui.catalog.guard.discard_go"),
        Pending::Discard => tr("ui.catalog.guard.discard"),
    };
    banner(
        AppIcon::Failure,
        theme::ACCENT,
        theme::UNSAVED_BG,
        trf("ui.catalog.guard.title", &[("name", name.to_owned())]),
        tr("ui.catalog.guard.body"),
        vec![
            button(
                "catalog-guard-keep",
                tr("ui.catalog.guard.keep"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |this, _, window, cx| on_keep(this, window, cx)))
            .into_any_element(),
            button("catalog-guard-discard", go, BtnKind::Danger)
                .on_click(cx.listener(move |this, _, window, cx| on_discard(this, window, cx)))
                .into_any_element(),
        ],
    )
}
