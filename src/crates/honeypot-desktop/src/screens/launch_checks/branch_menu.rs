//! The branch the agent of another machine starts from: the button that says it, and the list.

use gpui_kit::component::input::Input;
use honeypot_ui::i18n::trn;
use honeypot_view::code_start::{MenuRow, RepoPlan, menu_rows};
use jiff::Timestamp;

use super::*;
use crate::screens::link_picker;
use crate::screens::pickers::Menu;

const HEIGHT: f32 = 36.;

/// The button. `ix`: which repository of the launch.
pub(super) fn picker(
    shell: &Shell,
    subject: &Subject,
    ix: usize,
    repo: &RepoPlan,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let menu = Menu::Branch(subject.place, ix);
    let open = shell.open_menu == Some(menu);
    let name = repo.branch().unwrap_or_default().to_owned();
    let label = format!("{} : {name}", tr("ui.machines.code.column.branch"));
    focusable(
        div()
            .id(subject.id(&format!("branch-{ix}")))
            .flex()
            .items_center()
            .gap_2()
            .h(px(HEIGHT))
            .w_full()
            .px_3()
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(if open {
                theme::TEXT
            } else {
                theme::BORDER_STRONG
            }))
            .bg(c(theme::SURFACE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label)
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
            .child(icon(AppIcon::Branch, ICON_SMALL))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(theme::mono())
                    .child(name),
            )
            .child(icon(AppIcon::ChevronDown, ICON_SMALL)),
    )
    .on_click(cx.listener(move |shell, _, window, cx| {
        if shell.open_menu == Some(menu) {
            shell.open_menu = None;
            cx.notify();
        } else {
            open_menu(shell, menu, window, cx);
        }
    }))
}

/// The list, when it is open: `gap` under the button, from the left edge of what holds both.
pub(super) fn menu(
    shell: &Shell,
    subject: &Subject,
    ix: usize,
    repo: &RepoPlan,
    gap: f32,
    width: f32,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    (shell.open_menu == Some(Menu::Branch(subject.place, ix))).then(|| {
        div()
            .absolute()
            .left_0()
            .top(px(HEIGHT + gap))
            .child(deferred(
                anchored()
                    .anchor(Anchor::TopLeft)
                    .snap_to_window_with_margin(px(8.))
                    .child(list(shell, subject, repo, width, cx)),
            ))
    })
}

fn open_menu(shell: &mut Shell, menu: Menu, window: &mut Window, cx: &mut Context<Shell>) {
    shell.open_menu = Some(menu);
    link_picker::start_search(shell, window, cx);
    shell.picker_search.update(cx, |input, cx| {
        input.set_placeholder(tr("ui.machines.code.branch.search"), window, cx);
    });
    cx.notify();
}

fn list(
    shell: &Shell,
    subject: &Subject,
    repo: &RepoPlan,
    width: f32,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let label = tr("ui.machines.code.branch.search");
    let query = shell.picker_search.read(cx).value();
    let (rows, left) = menu_rows(&repo.branches, &query, Timestamp::now());
    let none = rows
        .is_empty()
        .then(|| muted(tr("ui.machines.code.branch.none")).p_3());
    let more = (left > 0).then(|| muted(trn("ui.machines.code.branch.more", left)).p_3());
    let rows: Vec<_> = rows
        .into_iter()
        .map(|line| row(subject, &repo.name, line, cx))
        .collect();
    let search = Input::new(&shell.picker_search)
        .appearance(false)
        .prefix(icon_colored(
            AppIcon::Search,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ))
        .aria_label(label);
    div()
        .id("branch-menu")
        .occlude()
        .w(px(width))
        .p_1p5()
        .flex()
        .flex_col()
        .gap_1()
        .bg(c(theme::SURFACE))
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .rounded(theme::radius_menu())
        .shadow(theme::shadow_floating())
        .child(search)
        .child(div().h(px(1.)).flex_none().bg(c(theme::BORDER)))
        .child(
            div()
                .id("branch-menu-rows")
                .flex()
                .flex_col()
                .max_h(px(300.))
                .overflow_y_scroll()
                .children(rows)
                .children(none)
                .children(more),
        )
}

fn row(subject: &Subject, repo: &str, line: MenuRow, cx: &mut Context<Shell>) -> Stateful<Div> {
    let words = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(
            div()
                .truncate()
                .font_family(theme::mono())
                .font_weight(FontWeight::MEDIUM)
                .child(line.name.clone()),
        )
        .child(muted(line.what.clone()));
    let right = div()
        .flex_none()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(line.right);
    let tick = div()
        .flex_none()
        .w(px(ICON_SMALL))
        .children(line.chosen.then(|| icon(AppIcon::Check, ICON_SMALL)));
    let view = div()
        .id(SharedString::from(format!("branch-{}", line.name)))
        .flex()
        .flex_none()
        .items_start()
        .gap_3()
        .px_3()
        .py(px(9.))
        .rounded(theme::radius_small())
        .cursor_pointer()
        .role(Role::MenuItem)
        .aria_label(format!("{}. {}", line.name, line.what))
        .aria_selected(line.chosen)
        .text_size(theme::text_secondary())
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .child(
            div()
                .flex_none()
                .pt(px(2.))
                .child(icon(line.icon, ICON_SMALL)),
        )
        .child(words)
        .child(right)
        .child(tick);
    let view = if line.chosen {
        view.bg(c(theme::SURFACE_MUTED))
    } else {
        view
    };
    let (subject, repo, name) = (subject.clone(), repo.to_owned(), line.name);
    focusable(view).on_click(cx.listener(move |shell, _, _, cx| {
        shell.open_menu = None;
        start::choose(
            shell,
            &subject,
            |choices| {
                choices.branches.insert(repo.clone(), name.clone());
                // It was said of the commits of another branch.
                choices.send = false;
            },
            cx,
        );
    }))
}

/// Demo: the list of the first repository is open.
pub fn demo(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    open_menu(shell, Menu::Branch(Place::NewTask, 0), window, cx);
}
