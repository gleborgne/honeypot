//! The Home (DESIGN.md "Dashboard"): what waits for the user, what runs on its own, what waits
//! for a slot, what to resume, what finished today. One line per task; the numbers and the
//! groups come from `viewmodel::home_view`, the same counts as the header and the task list.

use gpui_kit::*;
use jiff::Timestamp;

use crate::app::{Route, Shell};
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::layout::{self, Breakpoint};
use crate::theme::{self, c};
use crate::viewmodel::{self, HomeGroup, HomeRow, HomeVm};

pub struct HomeState {
    /// "Terminées aujourd'hui" is folded until the user opens it.
    show_done: bool,
    focus: FocusHandle,
    scroll: ScrollHandle,
}

impl HomeState {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            show_done: false,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
        }
    }
}

actions!(home, [StartDecisions]);

/// The key that opens the decision series from the Home.
const START_KEY: &str = "i";

/// I: start the decisions. Not while typing.
pub fn key_bindings() -> Vec<KeyBinding> {
    vec![KeyBinding::new(
        START_KEY,
        StartDecisions,
        Some("Home && !Input"),
    )]
}

/// The icon of a group title.
fn group_icon(group: HomeGroup) -> AppIcon {
    match group {
        HomeGroup::YourTurn => AppIcon::HumanGate,
        HomeGroup::Running => AppIcon::StateRunning,
        HomeGroup::WaitingSlot => AppIcon::StateWaitingSlot,
        HomeGroup::ToResume => AppIcon::CircleAlert,
        HomeGroup::DoneToday => AppIcon::CircleCheck,
    }
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let now = Timestamp::now();
    let project = shell.project.as_ref().map(|p| p.as_str().to_owned());
    let vm = viewmodel::home_view(
        &shell.store.tasks,
        &shell.store.inbox,
        project.as_deref(),
        now,
        viewmodel::local_day_start(now),
    );
    let focus = shell.home.focus.clone();
    layout::claim_focus(shell, &focus, window, cx);
    let wide = Breakpoint::of(window) == Breakpoint::Wide;

    let mut head = div()
        .flex()
        .flex_col()
        .gap_1()
        .child(page_title(tr("ui.nav.home")));
    if let Some(summary) = viewmodel::home_summary_text(&vm, vm.since.map(viewmodel::local_clock)) {
        head = head.child(muted(summary));
    }
    let digest = crate::screens::concierge::home_panel(shell, cx);

    let state = SectionState {
        show_done: shell.home.show_done,
        why_width: if Breakpoint::of(window) == Breakpoint::Compact {
            240.
        } else {
            360.
        },
    };
    // The calm panel comes first: when it shows, nothing waits for the user.
    let sections = |groups: &[HomeGroup], with_calm: bool, cx: &mut Context<Shell>| {
        let mut column = div()
            .flex()
            .flex_col()
            .gap_6()
            .min_w_0()
            .children((with_calm && vm.calm()).then(|| calm_panel(&vm)));
        for group in groups {
            if !vm.rows(*group).is_empty() {
                column = column.child(group_section(state, &vm, *group, cx));
            }
        }
        column
    };

    let body = if wide {
        // Two columns: what needs the user on the left, what runs on its own on the right.
        let left = sections(&[HomeGroup::YourTurn, HomeGroup::ToResume], true, cx).flex_1();
        let right = sections(
            &[
                HomeGroup::Running,
                HomeGroup::WaitingSlot,
                HomeGroup::DoneToday,
            ],
            false,
            cx,
        )
        .flex_1();
        div().flex().items_start().gap_8().child(left).child(right)
    } else {
        sections(&HomeGroup::ORDER, true, cx)
    };

    div()
        .id("home")
        .key_context("Home")
        .track_focus(&focus)
        .on_action(
            cx.listener(|this, _: &StartDecisions, window, cx| this.go(Route::Inbox, window, cx)),
        )
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&shell.home.scroll)
        .child(
            div()
                .flex()
                .flex_col()
                .gap_6()
                .px_6()
                .pt_5()
                .pb_8()
                .child(head)
                .children(digest)
                .child(body),
        )
        .into_any_element()
}

/// What a group section reads from the Home state.
#[derive(Clone, Copy)]
struct SectionState {
    show_done: bool,
    /// Width of the "why" column: wider once the window has room.
    why_width: f32,
}

/// "Rien ne t'attend." then what runs on its own.
fn calm_panel(vm: &HomeVm) -> Div {
    let (title, detail) = viewmodel::home_calm_text(vm);
    card()
        .flex_row()
        .items_center()
        .gap_3()
        .px_5()
        .py_4()
        .child(icon_colored(
            AppIcon::CircleCheck,
            ICON_EMPTY,
            theme::SUCCESS,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(theme::TEXT))
                        .child(title),
                )
                .child(muted(detail)),
        )
}

fn group_section(
    state: SectionState,
    vm: &HomeVm,
    group: HomeGroup,
    cx: &mut Context<Shell>,
) -> Div {
    let rows = vm.rows(group);
    let color = group.family().color();
    let count = match group {
        HomeGroup::YourTurn => viewmodel::your_turn_text(vm.your_turn),
        _ => rows.len().to_string(),
    };
    let folded = group == HomeGroup::DoneToday && !state.show_done;
    let mut title = div()
        .id(format!("home-group-{group:?}"))
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(32.))
        .child(icon_colored(group_icon(group), ICON, color))
        .child(
            div()
                .text_size(px(theme::TEXT_BODY))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(theme::TEXT))
                .child(tr(group.title_key())),
        )
        .child(muted(count));
    if group == HomeGroup::DoneToday {
        // The fold: the whole title is the toggle.
        title = focusable(
            title
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(tr(group.title_key()))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.home.show_done = !this.home.show_done;
                    cx.notify();
                })),
        )
        .child(icon_colored(
            if folded {
                AppIcon::ChevronRight
            } else {
                AppIcon::ChevronDown
            },
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ));
    }
    let mut header = div().flex().items_center().gap_3().child(title);
    if group == HomeGroup::YourTurn {
        let start = button_with_icon(
            "home-start",
            AppIcon::Inbox,
            tr("ui.home.start"),
            BtnKind::Primary,
        )
        .on_click(cx.listener(|this, _, window, cx| this.go(Route::Inbox, window, cx)));
        header = header.child(div().flex_1()).child(with_tooltip_lines(
            start,
            vec![
                tr("ui.home.start_hint"),
                trf("ui.shortcut.key", &[("key", START_KEY.to_uppercase())]),
            ],
        ));
    }
    if group == HomeGroup::ToResume {
        let cards: Vec<&crate::client::TaskCard> = rows.iter().map(|r| &r.card).collect();
        if let Some(resume) =
            crate::screens::lifecycle::resume_all_button("home-resume-all", &cards, cx)
        {
            header = header.child(div().flex_1()).child(resume);
        }
    }
    let mut section = div().flex().flex_col().gap_2().child(header);
    if !folded {
        let mut list = card().overflow_hidden();
        for (i, row) in rows.iter().enumerate() {
            list = list.child(row_view(row, group, i > 0, state.why_width, cx));
        }
        section = section.child(list);
    }
    section
}

/// One task: state, name and project, step, why, since when.
/// "2 workstreams : API avance · Site web à toi": the workstreams of a parent, one line.
fn workstream_strip(row: &HomeRow) -> Option<Div> {
    if row.workstreams.is_empty() {
        return None;
    }
    // It wraps on a narrow window rather than cutting a state off.
    let mut strip = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_1p5()
        .gap_y_0p5()
        .min_w_0()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(
            div()
                .flex_none()
                .child(viewmodel::workstream_strip_label(row.workstreams.len())),
        );
    for (ix, pill) in row.workstreams.iter().enumerate() {
        if ix > 0 {
            strip = strip.child(div().flex_none().child("·"));
        }
        let word = div()
            .flex_none()
            .whitespace_nowrap()
            .child(format!("{} {}", pill.project, pill.word));
        strip = strip.child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_1()
                .child(icon_colored(pill.icon, ICON_SMALL, pill.family.color()))
                .child(if pill.your_turn {
                    word.text_color(c(theme::TEXT))
                        .font_weight(FontWeight::MEDIUM)
                } else {
                    word
                }),
        );
    }
    Some(strip)
}

fn row_view(
    row: &HomeRow,
    group: HomeGroup,
    divider: bool,
    why_width: f32,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let family = row.badge.family();
    let id = row.card.id.clone();
    let review = row.review;
    let mut why = div()
        .flex()
        .items_center()
        .gap_3()
        .w(px(why_width))
        .flex_none()
        .min_w_0()
        .text_size(px(theme::TEXT_SECONDARY));
    if let Some(reason) = &row.reason {
        let color = if group == HomeGroup::ToResume {
            theme::DANGER
        } else {
            theme::TEXT_STRONG_MUTED
        };
        // A long reason is cut: its tooltip holds the full text.
        why = why.child(with_tooltip(
            div()
                .id(format!("home-reason-{}", row.card.id))
                .min_w_0()
                .truncate()
                .text_color(c(color))
                .child(reason.clone()),
            SharedString::from(reason.clone()),
        ));
    }
    if let Some(quiet) = &row.quiet {
        why = why.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .min_w_0()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(icon_colored(AppIcon::Quiet, ICON_SMALL, theme::TEXT_SUBTLE))
                .child(div().min_w_0().truncate().child(quiet.clone())),
        );
    }
    let mut view = div()
        .id(format!("home-row-{}", row.card.id))
        .flex()
        .items_center()
        .gap_4()
        .px_4()
        .py(px(10.))
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(row.card.title.clone())
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        .on_click(cx.listener(move |this, _, window, cx| {
            if group == HomeGroup::YourTurn {
                // A decision row opens its decision in the inbox; a review opens the review.
                if review {
                    this.go(Route::Review(id.clone()), window, cx);
                } else {
                    // A workstream decision counts for its parent: it opens too.
                    let first = crate::screens::inbox::ordered(this)
                        .into_iter()
                        .find(|d| d.concerns(&id));
                    if let Some(decision) = first {
                        crate::screens::inbox::select(this, decision.id);
                    }
                    this.go(Route::Inbox, window, cx);
                }
            } else {
                this.open_task(&id, window, cx);
            }
        }))
        .child(with_tooltip(
            div()
                .id(format!("home-state-{}", row.card.id))
                .flex_none()
                .child(icon_colored(row.badge.icon(), ICON, family.color())),
            tr(row.badge.label_key()),
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .items_baseline()
                        .gap_2()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c(theme::TEXT))
                                .child(row.card.title.clone()),
                        )
                        .children(row.stuck.as_ref().map(|why| {
                            alert_pill(
                                format!("home-stuck-{}", row.card.id),
                                AppIcon::Stuck,
                                tr("ui.stall.badge"),
                                SharedString::from(why.clone()),
                            )
                        }))
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(row.card.project_label()),
                        ),
                )
                .children(workstream_strip(row)),
        )
        .child(
            div()
                .w(px(200.))
                .flex_none()
                .min_w_0()
                .truncate()
                .font_family(theme::MONO)
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(row.step.clone().unwrap_or_default()),
        )
        .child(why)
        .child(
            div()
                .w(px(120.))
                .flex_none()
                .text_right()
                .truncate()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(row.since.clone().unwrap_or_default()),
        );
    if divider {
        view = view.border_t_1().border_color(c(theme::BORDER));
    }
    focusable(view)
}
