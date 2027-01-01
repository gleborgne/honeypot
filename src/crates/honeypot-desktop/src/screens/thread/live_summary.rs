//! The task summary keeps the same sources and actions across tabs.
use gpui_kit::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown::markdown;
use honeypot_ui::motion;
use honeypot_ui::theme::{self, c};
use honeypot_ui::zones::Zone;
use honeypot_view::board::{Row, preview};
use honeypot_view::tabs::Tab;

use super::{home_request, home_status, open_source, open_tab, report_delivery, scene};
use crate::app::Shell;

pub(super) fn header(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let docked = shell.thread.summary_docked;
    let label = if docked {
        "ui.thread.hide_summary"
    } else {
        "ui.sheet.page.talk"
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .px_4()
        .py_2()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(home_status::column_title(tr("ui.thread.live_summary")))
        .child(
            button("summary-return", tr(label), BtnKind::Ghost).on_click(cx.listener(
                move |this, _, _, cx| {
                    if docked {
                        this.thread.summary_choice = Some(false);
                    }
                    this.thread.prefer_talk = true;
                    cx.notify();
                },
            )),
        )
}

pub(super) fn align(content: Div) -> Div {
    content.w_full().max_w(px(820.)).mx_auto().px_4()
}

pub(super) fn reading(
    shell: &Shell,
    row: &Row,
    doc: &honeypot_client::board::DocumentName,
    decision: &honeypot_client::Decision,
    cx: &mut Context<Shell>,
) -> Div {
    use honeypot_view::board::synthesis;
    let text = synthesis::review(&row.task, decision);
    let detail = shell
        .thread
        .page(&Tab::Home)
        .document
        .as_ref()
        .filter(|read| read.summary.name == doc.name && read.summary.version == doc.version)
        .map(|read| read.text.clone())
        .unwrap_or_else(|| text.clone());
    let target = DocumentLink {
        shell: cx.weak_entity(),
        task: row.task.id.clone(),
        name: doc.name.clone(),
        version: doc.version,
    };
    let preview = target.clone();
    let title = doc.title.clone();
    let read = button(
        "summary-read-report",
        tr("ui.report.read"),
        BtnKind::Primary,
    )
    .hoverable_tooltip(move |_, cx| tip(&title, &detail, Some(preview.clone()), cx))
    .on_click(move |_, _, cx| target.open(cx));
    let evidence = synthesis::featured(&row.task)
        .or_else(|| synthesis::result(&row.task, Some(decision)))
        .filter(|source| source.name != doc.name)
        .map(|source| document_link(row, source, false, cx));
    align(
        section("ui.report.title")
            .gap_2()
            .py_4()
            .child(div().child(text))
            .child(report_delivery::view(shell, read, true, cx))
            .children(evidence),
    )
}

pub(super) fn body(
    shell: &Shell,
    row: &Row,
    changes: Vec<String>,
    has_cards: bool,
    reading: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let summary = preview(row, &scene(shell));
    let say = summary.say.whole();
    let show_say =
        !reading && (!has_cards || summary.say.kind != honeypot_view::board::SayKind::Decision);
    let current = summary.current.filter(|_| summary.parallel.is_none());
    let mut body = align(div())
        .flex()
        .flex_col()
        .flex_none()
        .gap_3()
        .py_4()
        .children(
            summary
                .warning
                .map(|text| div().text_color(c(theme::DANGER)).child(text)),
        )
        .children(show_say.then(|| div().font_weight(FontWeight::SEMIBOLD).child(say)));
    if !changes.is_empty() {
        body = body.child(
            section("ui.thread.since_summary")
                .gap_1()
                .children(changes.into_iter().map(|text| div().child(text))),
        );
    }
    let status = div()
        .flex()
        .flex_col()
        .line_height(relative(1.4))
        .children(
            summary
                .parallel
                .or_else(|| current.map(|c| c.text))
                .map(|text| div().font_weight(FontWeight::MEDIUM).child(text)),
        )
        .children(summary.measure.map(|measure| muted(measure.line())))
        .children((!summary.place.is_empty()).then(|| muted(summary.place)));
    body = body.child(status);
    // Keep the result beside its conclusion even when a decision card replaces
    // the headline. A report from another execution stays in the archive.
    let result = honeypot_view::board::synthesis::featured(&row.task)
        .filter(|_| row.decision.is_none())
        .or_else(|| honeypot_view::board::synthesis::result(&row.task, row.decision.as_ref()));
    if let Some(doc) = result.filter(|_| !reading) {
        let detail = doc
            .report
            .as_ref()
            .map(|r| r.summary.as_str())
            .filter(|text| !text.is_empty())
            .unwrap_or(&doc.conclusion);
        let fresh = row
            .task
            .recap
            .as_ref()
            .is_none_or(|entry| doc.published_at.is_some_and(|at| at > entry.ended_at));
        // The waiting card gives the action, not the recommendation inside a report.
        let reviewing = !show_say && summary.say.text.contains(detail);
        if !detail.is_empty() && (reviewing || (fresh && !summary.say.text.contains(detail))) {
            body = body.child(div().line_clamp(3).text_ellipsis().child(detail.to_owned()));
        }
        body = body.child(document_link(row, doc, false, cx));
    }
    if !reading {
        body = body.children(report_delivery::alone(shell, cx));
    }
    if let Some(entry) = &row.task.recap
        && let Some(when) = summary.recap_when
    {
        let batch = entry.batch.clone();
        let show = button(
            "summary-logbook",
            format!("{} · {when}", tr("ui.thread.recap_open")),
            BtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.thread.prefer_talk = true;
            open_tab(this, Tab::Home, cx);
            super::logbook::reveal(this, Some(&batch), cx);
        }));
        let mut note = section("ui.board.latest_recap").gap_2();
        for line in summary.recap {
            let measurement = line.lead == tr("ui.focus.change");
            let mut part = div().flex().flex_col().child(muted(line.lead));
            if measurement {
                part = part
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(theme::text_heading());
            }
            note = note.child(part.child(line.text));
        }
        body = body.child(note.child(show));
    }
    if !summary.facts.is_empty() {
        let clock_width = if summary
            .facts
            .iter()
            .take(3)
            .any(|fact| fact.when.chars().count() > 8)
        {
            106.
        } else {
            64.
        };
        let rows = summary.facts.into_iter().take(3).map(|fact| {
            div()
                .flex()
                .items_start()
                .gap_2()
                .line_height(relative(1.35))
                .text_size(theme::text_secondary())
                .child(muted(fact.when).w(px(clock_width)).flex_none())
                .child(div().flex_1().min_w_0().child(fact.text))
        });
        body = body.child(section("ui.calm.tab.activity").children(rows));
    }
    let groups = honeypot_view::documents::document_groups(
        &row.task.document_names,
        &shell.thread.documents,
    );
    let mut groups = groups;
    if reading || result.is_some() {
        for group in &mut groups {
            group.documents.retain(|doc| {
                if reading {
                    doc.report.is_none()
                        && !honeypot_view::board::synthesis::featured(&row.task)
                            .or(result)
                            .is_some_and(|shown| doc.name == shown.name)
                } else {
                    !result.is_some_and(|shown| doc.name == shown.name)
                }
            });
        }
        groups.retain(|group| !group.documents.is_empty());
    }
    if !groups.is_empty() {
        let mut list = section("ui.thread.documents");
        for group in groups {
            list = list.child(
                muted(tr(group.label_key))
                    .font_weight(FontWeight::SEMIBOLD)
                    .pt_1(),
            );
            for doc in group.documents {
                let previous = summary
                    .sources
                    .iter()
                    .any(|s| s.document == doc.name && s.previous);
                list = list.child(document_link(row, doc, previous, cx));
            }
        }
        body = body.child(list);
    }
    body
}

fn document_link(
    row: &Row,
    doc: &honeypot_client::board::DocumentName,
    previous: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let name = doc.name.clone();
    let version = doc.version;
    let title = if doc.title.is_empty() {
        name.clone()
    } else {
        doc.title.clone()
    };
    let date = doc
        .published_at
        .map(honeypot_view::viewmodel::scheduled_when);
    let mut heading = title.clone();
    if version > 0 {
        heading.push_str(&format!(" · v{version}"));
    }
    if previous {
        heading = format!("{} · {heading}", tr("ui.board.variant"));
    }
    let detail = doc
        .report
        .as_ref()
        .map(|r| &r.summary)
        .filter(|s| !s.is_empty())
        .unwrap_or(&doc.conclusion)
        .clone();
    let target = DocumentLink {
        shell: cx.weak_entity(),
        task: row.task.id.clone(),
        name: name.clone(),
        version,
    };
    let preview = target.clone();
    focusable(div().id(format!("summary-link-{name}")))
        .role(Role::Button)
        .aria_label(heading.clone())
        .cursor_pointer()
        .flex()
        .items_center()
        .gap_2()
        .line_height(relative(1.4))
        .py(px(2.))
        .w_full()
        .hover(|style| style.bg(c(theme::SURFACE)))
        .child(div().flex_1().min_w_0().truncate().underline().child(title))
        .children(date.map(|date| muted(date).flex_none()))
        .hoverable_tooltip(move |_, cx| tip(&heading, &detail, Some(preview.clone()), cx))
        .on_click(move |_, _, cx| target.open(cx))
}

fn section(title: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .pt_2()
        .child(home_status::column_title(tr(title)).mb_1())
}

pub(super) fn request(
    shell: &mut Shell,
    row: &Row,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let expanded = shell.thread.page(&Tab::Home).show_request;
    let title = tr("ui.thread.request");
    let text = row.task.description.clone();
    let excerpt = if text.trim().is_empty() {
        tr("ui.description.empty").to_string()
    } else {
        honeypot_view::thread::excerpt(&text)
    };
    let arrow = if expanded {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    let mut line = focusable(div().id("summary-brief"))
        .role(Role::Button)
        .aria_label(title.clone())
        .aria_expanded(expanded)
        .cursor_pointer()
        .flex()
        .items_start()
        .gap_2()
        .px_4()
        .py_2()
        // On the middle of the first line.
        .child(icon(arrow, ICON_SMALL).flex_none().mt(px(4.)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.thread.page_mut(&Tab::Home).show_request = !expanded;
            cx.notify();
        }));
    let result = div()
        .flex()
        .flex_col()
        .flex_none()
        .border_b_1()
        .border_color(c(theme::BORDER));
    if expanded {
        line = line.child(muted(title));
        let whole = div()
            .id("summary-full-request")
            .px_4()
            .pb_2()
            .child(home_request::details(shell, row, None, window, cx));
        (result.child(line)).child(unfolds(shell, Some(whole)))
    } else {
        line = line.child(
            div()
                .flex_1()
                .min_w_0()
                .line_clamp(4)
                .text_ellipsis()
                .child(excerpt),
        );
        if !text.is_empty() {
            line = line.hoverable_tooltip(move |_, cx| tip(&title, &text, None, cx));
        }
        result.child(line).child(unfolds(shell, None))
    }
}

fn unfolds(shell: &Shell, whole: Option<Stateful<Div>>) -> Zone {
    (shell.veils).unfolding("request-unfolds", theme::SURFACE_SOFT, whole)
}

#[derive(Clone)]
struct DocumentLink {
    shell: WeakEntity<Shell>,
    task: honeypot_core::TaskId,
    name: String,
    version: u32,
}

impl DocumentLink {
    fn open(&self, cx: &mut App) {
        cx.stop_propagation();
        let _ = self.shell.update(cx, |shell, cx| {
            if shell.thread.task.as_ref() != Some(&self.task) {
                return;
            }
            if self.version > 0 {
                open_source(shell, &self.name, self.version, cx);
            } else {
                open_tab(shell, Tab::Document(self.name.clone()), cx);
            }
        });
    }
}

struct SummaryTip {
    document: Option<DocumentLink>,
    title: String,
    text: String,
}

fn tip(title: &str, text: &str, document: Option<DocumentLink>, cx: &mut App) -> AnyView {
    cx.new(|_| SummaryTip {
        document,
        title: title.to_owned(),
        text: text.to_owned(),
    })
    .into()
}

impl Render for SummaryTip {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let content = div()
            .id("summary-tip-content")
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.title.clone()),
            )
            .children((!self.text.is_empty()).then(|| {
                div().pt_2().child(
                    markdown("summary-detail", self.text.clone())
                        .selectable(self.document.is_none())
                        .text_size(theme::text_body()),
                )
            }));
        let panel = div()
            .id("summary-tip")
            .occlude()
            .flex()
            .flex_col()
            .w(px(540.).min(size.width - px(32.)))
            .max_h(px(480.).min(size.height - px(64.)))
            .p_4()
            .rounded(theme::radius())
            .shadow(theme::shadow_floating())
            .bg(c(theme::SURFACE))
            .text_color(c(theme::TEXT))
            .text_size(theme::text_body())
            .child(content);
        let Some(target) = self.document.clone() else {
            return motion::tip(panel);
        };
        let label = tr("ui.thread.read_all");
        let panel = panel
            .role(Role::Link)
            .aria_label(format!("{} · {}", label, self.title))
            .cursor_pointer()
            .on_click(move |_, _, cx| target.open(cx))
            .child(
                div()
                    .flex_none()
                    .pt_2()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c(theme::WRITE))
                    .underline()
                    .child(label),
            );
        motion::tip(panel)
    }
}
