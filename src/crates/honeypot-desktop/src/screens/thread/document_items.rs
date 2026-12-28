//! The points a document asks to handle: their state, their history, and what the human decides.
//! Those of an old version are read only: as they were published, or as they are today.

use gpui_kit::*;
use honeypot_core::{Actor, ItemStatus, TaskId};
use jiff::Timestamp;

use super::document_state::marked;
use super::home_points::at_work;
use super::page_parts::segment_line;
use crate::app::Shell;
use crate::screens::cut_notice::{named, open_is_quiet, writing, writing_icon};
use honeypot_client::board::{DocumentDetail, DocumentItem};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::segmented;
use honeypot_view::documents::{Tracking, tracked_items, tracking_choices};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, ItemFilter};

/// The name of the place of a point, to scroll to it.
fn place_of(item: &str) -> String {
    format!("item-{item}")
}

/// Unfolds a point and goes to it.
pub(super) fn show(
    shell: &mut Shell,
    tab: &Tab,
    item: &str,
    _: &mut Window,
    cx: &mut Context<Shell>,
) {
    let page = shell.thread.page_mut(tab);
    page.filter = ItemFilter::default();
    page.open_item = Some(item.to_owned());
    page.paper.compare_with(None);
    page.paper.go_to(place_of(item));
    cx.notify();
}

/// `None`: the document has no point.
pub(super) fn items(
    shell: &Shell,
    tab: &Tab,
    task: &TaskId,
    detail: &DocumentDetail,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let which = shell.thread.page(tab).paper.tracking;
    let choices = tracking_choices(detail);
    let old = detail.shown_version < detail.summary.version;
    let all = tracked_items(detail, which);
    if all.is_empty() && choices.is_none() {
        return None;
    }
    let title = div()
        .flex_1()
        .min_w_0()
        .font_family(theme::display())
        .text_size(theme::text_title())
        .font_weight(FontWeight::SEMIBOLD)
        .child(tr(if old {
            "ui.document.items.old"
        } else {
            "ui.document.items"
        }));
    let head = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_4()
        .gap_y_2()
        .child(title);
    let mut list = div().flex().flex_col();
    if old {
        let switch = choices.map(|[one, other]| {
            let tab = tab.clone();
            let choice =
                |(which, label): (Tracking, String), sign| (which, sign, SharedString::from(label));
            segmented(
                "document-tracking",
                which,
                &[
                    choice(one, AppIcon::FileRead),
                    choice(other, AppIcon::Points),
                ],
                cx,
                move |shell: &mut Shell, which, _, cx| {
                    shell.thread.page_mut(&tab).paper.tracking = which;
                    cx.notify();
                },
            )
        });
        for (ix, item) in all.iter().enumerate() {
            list = list.child(old_row(item, ix > 0));
        }
        if all.is_empty() {
            list = list.child(muted(tr("ui.thread.items.none")));
        }
        return Some(block(head.children(switch), list));
    }
    let counts = &detail.summary.counts;
    let progress = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_3()
        .gap_y_1()
        .children(
            (counts.total <= 14).then(|| segment_line(&model::item_segments(counts), 18., true)),
        )
        .child(
            div()
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(model::counts_text(counts)),
        );
    let chosen = shell.thread.page(tab).filter;
    list = list.child(filters(tab, all, chosen, cx));
    let mut kept = 0;
    let cut = open_is_quiet(shell);
    for item in all.iter().filter(|item| chosen.keeps(item.status)) {
        let row = Row {
            tab,
            task,
            document: &detail.summary.name,
            item,
            cut,
        };
        list = list.child(row.view(shell, kept > 0, cx));
        kept += 1;
    }
    if kept == 0 {
        list = list.child(muted(tr("ui.thread.items.none")));
    }
    Some(block(head.child(progress), list))
}

fn block(head: Div, list: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap_2()
        .child(head)
        .child(list)
}

fn filters(tab: &Tab, items: &[DocumentItem], chosen: ItemFilter, cx: &mut Context<Shell>) -> Div {
    let mut filters = div().flex().flex_wrap().gap_1p5().pb_1();
    for filter in ItemFilter::ALL {
        let n = items.iter().filter(|i| filter.keeps(i.status)).count();
        let on = filter == chosen;
        let page = tab.clone();
        let label = format!("{}, {n}", tr(filter.label_key()));
        let pill = focusable(
            div()
                .id(filter.label_key())
                .flex()
                .items_center()
                .h(px(36.))
                .px(px(14.))
                .rounded_full()
                .border_1()
                .text_size(theme::text_secondary())
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(label.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.thread.page_mut(&page).filter = filter;
                    cx.notify();
                })),
        )
        .child(label);
        filters = filters.child(if filter == ItemFilter::ToVerify && n > 0 {
            let pill = pill
                .bg(c(theme::YOUR_TURN_BG))
                .font_weight(FontWeight::SEMIBOLD);
            if on {
                pill.border_color(c(theme::TEXT))
            } else {
                pill.border_color(c(theme::YOUR_TURN_BORDER))
                    .hover(|s| s.border_color(c(theme::TEXT_STRONG_MUTED)))
            }
        } else if on {
            pill.bg(c(theme::SURFACE_MUTED))
                .border_color(c(theme::BORDER_STRONG))
                .font_weight(FontWeight::MEDIUM)
        } else {
            pill.border_color(c(theme::BORDER))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        });
    }
    filters
}

fn set_status(
    shell: &mut Shell,
    task: TaskId,
    document: String,
    item: String,
    status: ItemStatus,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    // Dropping needs a reason; the human's own choice is one.
    let note = (status == ItemStatus::Dropped).then(|| tr("ui.thread.items.dropped_by_you").into());
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| client.set_item(&task, &document, &item, status, note),
        |_, (), _, _| {},
    );
}

pub(super) fn item_sign(status: ItemStatus) -> (AppIcon, theme::Color) {
    match status {
        ItemStatus::Verified => (AppIcon::Verified, theme::SUCCESS),
        ItemStatus::Done => (AppIcon::CircleCheck, theme::SUCCESS),
        ItemStatus::Doing => (AppIcon::Doing, theme::RUNNING),
        ItemStatus::Todo => (AppIcon::CircleTodo, theme::TEXT_SUBTLE),
        ItemStatus::Dropped => (AppIcon::Kept, theme::TEXT_SUBTLE),
    }
}

fn sign(status: ItemStatus) -> Div {
    let (name, color) = item_sign(status);
    div()
        .flex_none()
        .mt(px(2.))
        .child(icon_colored(name, ICON, color))
}

fn status_words(status: ItemStatus) -> Div {
    let key = match status {
        ItemStatus::Done => "ui.thread.items.to_verify",
        status => status_key(status),
    };
    let words = div()
        .flex_none()
        .text_size(theme::text_meta())
        .child(tr(key));
    match status {
        ItemStatus::Done => words
            .rounded_full()
            .px_2()
            .py_0p5()
            .bg(c(theme::YOUR_TURN_BG))
            .font_weight(FontWeight::SEMIBOLD),
        ItemStatus::Verified => words.text_color(c(theme::SUCCESS)),
        _ => words.text_color(c(theme::TEXT_SUBTLE)),
    }
}

fn title(item: &DocumentItem) -> Div {
    let title = div().child(item.title.clone());
    match item.status {
        ItemStatus::Dropped => title.text_color(c(theme::TEXT_SUBTLE)),
        _ => title,
    }
}

fn line(ruled: bool) -> Div {
    let line = div().flex().flex_col().min_w_0();
    if ruled {
        line.border_t_1().border_color(c(theme::BORDER))
    } else {
        line
    }
}

/// A point of an old version: nothing to do on it.
fn old_row(item: &DocumentItem, ruled: bool) -> Div {
    line(ruled).child(
        div()
            .flex()
            .items_start()
            .gap(px(10.))
            .py(px(9.))
            .child(sign(item.status))
            .child(title(item).flex_1().min_w_0())
            .child(status_words(item.status)),
    )
}

/// A point of the document as it is now.
struct Row<'a> {
    tab: &'a Tab,
    task: &'a TaskId,
    document: &'a str,
    item: &'a DocumentItem,
    cut: bool,
}

impl Row<'_> {
    /// Makes a button give `status` to the point.
    fn sets(
        &self,
        status: ItemStatus,
    ) -> impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static {
        let (task, document) = (self.task.clone(), self.document.to_owned());
        let item = self.item.id.clone();
        move |shell, window, cx| {
            let (task, document, item) = (task.clone(), document.clone(), item.clone());
            set_status(shell, task, document, item, status, window, cx);
        }
    }

    fn view(&self, shell: &Shell, ruled: bool, cx: &mut Context<Shell>) -> Div {
        let item = self.item;
        let page = shell.thread.page(self.tab);
        let open = page.open_item.as_ref() == Some(&item.id);
        let note = model::item_note(item);
        let agent = item.agent.as_ref().and_then(|a| match &a.actor {
            Actor::Agent(agent) => Some(agent),
            _ => None,
        });
        let check = (item.status == ItemStatus::Done).then(|| {
            let button = icon_button_lines(
                SharedString::from(format!("verify-{}", item.id)),
                AppIcon::Check,
                named(tr("ui.thread.items.verify"), self.cut),
                IconBtnKind::Ghost,
            );
            writing_icon(button, self.cut, cx, self.sets(ItemStatus::Verified))
        });
        let (id, tab) = (item.id.clone(), self.tab.clone());
        let head = focusable(
            div()
                .id(SharedString::from(format!("item-{}", item.id)))
                .flex()
                .items_start()
                .gap(px(10.))
                .py(px(9.))
                .rounded(theme::radius_tiny())
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(item.title.clone())
                .aria_expanded(open)
                .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let open = &mut this.thread.page_mut(&tab).open_item;
                    *open = (open.as_ref() != Some(&id)).then(|| id.clone());
                    cx.notify();
                })),
        )
        .child(sign(item.status))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(title(item))
                .children((!note.is_empty()).then(|| {
                    div()
                        .truncate()
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(note)
                }))
                .children(at_work(shell, item.status, agent)),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .child(status_words(item.status))
                .children(check),
        );
        line(ruled)
            .relative()
            .child(marked(shell, self.tab, place_of(&item.id)))
            .child(head)
            .children(open.then(|| self.details(cx)))
    }

    /// What the document says about the point, what happened to it, and the human's decisions.
    fn details(&self, cx: &mut Context<Shell>) -> Div {
        let item = self.item;
        let now = Timestamp::now();
        let mut block = div().flex().flex_col().gap_3().pl(px(26.)).pb_4();
        if let Some(section) = item.section.as_ref().filter(|s| !s.trim().is_empty()) {
            block = block.child(markdown(
                SharedString::from(format!("item-text-{}", item.id)),
                section.clone(),
            ));
        }
        for log in &item.log {
            let what = match (log.status, log.text.as_ref()) {
                (Some(status), Some(text)) => format!("{} · {text}", tr(status_key(status))),
                (Some(status), None) => tr(status_key(status)).to_string(),
                (None, Some(text)) => text.clone(),
                (None, None) => continue,
            };
            block = block.child(muted(trf(
                "ui.thread.items.log",
                &[
                    ("who", model::author_name(&log.by).to_string()),
                    ("time", model::stamp(log.at, now)),
                    ("what", what),
                ],
            )));
        }
        let mut buttons = div().flex().gap_2();
        let choices = [
            (ItemStatus::Todo, "redo", "ui.thread.items.redo"),
            (ItemStatus::Dropped, "drop", "ui.thread.items.drop"),
        ];
        for (status, id, key) in choices {
            if item.status == status {
                continue;
            }
            let id = SharedString::from(format!("{id}-{}", item.id));
            let button = low(button(id, tr(key), BtnKind::Secondary));
            buttons = buttons.child(writing(button, self.cut, cx, self.sets(status)));
        }
        block.child(buttons)
    }
}

fn status_key(status: ItemStatus) -> &'static str {
    match status {
        ItemStatus::Todo => "ui.thread.item.todo",
        ItemStatus::Doing => "ui.thread.item.doing",
        ItemStatus::Done => "ui.thread.item.done",
        ItemStatus::Verified => "ui.thread.item.verified",
        ItemStatus::Dropped => "ui.thread.item.dropped",
    }
}
