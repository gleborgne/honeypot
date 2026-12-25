//! The tool calls of an agent on its page: a line per group, a line per call, then what the call
//! gave back: its output, the changes it made, its pictures.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::agent_talk::{Reader, picture, toggles};
use crate::app::Shell;
use crate::screens::conversation::{SENT, stored_image};
use honeypot_client::{AttachmentSource, DiffLine};
use honeypot_ui::components::*;
use honeypot_ui::i18n::trn;
use honeypot_ui::images::Thumb;
use honeypot_ui::theme::{self, c};
use honeypot_view::thread::{self as model, Detail, Fold, Outcome, Picture, ToolLine, Verb};
use honeypot_view::viewmodel::{diff_colors, diff_sign};

/// Tallest detail: the rest scrolls inside.
const DETAIL_HEIGHT: f32 = 320.;

/// Height of a line of the list.
const LINE: f32 = 32.;

/// Calls in a row. One alone shows at once as its line. The pictures stay in view when the calls
/// are folded.
pub(super) fn tools(
    reader: &Reader,
    seq: u64,
    lines: &[ToolLine],
    cx: &mut Context<Shell>,
) -> AnyElement {
    let block = div().flex().flex_col().min_w_0().gap_1();
    let block = if let [line] = lines {
        block.child(tool(reader, line, cx))
    } else {
        let open = reader.is_open(Fold::Tools(seq));
        block
            .child(head(reader, seq, lines, open, cx))
            .children(open.then(|| {
                div()
                    .flex()
                    .flex_col()
                    .ml(px(7.))
                    .pl(px(17.))
                    .border_l_1()
                    .border_color(c(theme::BORDER))
                    .children(lines.iter().map(|line| tool(reader, line, cx)))
            }))
    };
    let pictures: Vec<_> = lines
        .iter()
        .flat_map(|line| pictures_of(reader, line, cx))
        .collect();
    block
        .children(
            (!pictures.is_empty())
                .then(|| div().flex().flex_wrap().gap_2().pt_1().children(pictures)),
        )
        .into_any_element()
}

/// The pictures of a call which can be read.
pub(super) fn pictures_of(
    reader: &Reader,
    line: &ToolLine,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let reading = &reader.page().reading;
    let source = AttachmentSource::Execution(reader.agent.execution.clone());
    let thumbs = &reader.shell.open_side().thumbs;
    let mut shown = Vec::new();
    for (n, made) in line.pictures.iter().enumerate() {
        let id = SharedString::from(format!("picture-{}-{n}", line.seq));
        let image = match made {
            Picture::Inline { media_type, .. } => {
                match reading.picture(line.seq, n, media_type, made) {
                    Some(image) => image,
                    None => continue,
                }
            }
            Picture::Stored(file) => match thumbs.get(&source, &file.file, &file.media_type) {
                Thumb::Ready(image) => image,
                Thumb::Loading | Thumb::Failed => {
                    shown.push(stored_image(id, &source, file, SENT, thumbs, cx));
                    continue;
                }
            },
        };
        shown.push(picture(id, image, cx));
    }
    shown
}

fn head(
    reader: &Reader,
    seq: u64,
    lines: &[ToolLine],
    open: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let same = lines.iter().all(|l| l.verb == lines[0].verb);
    let name = if same {
        verb_icon(lines[0].verb)
    } else {
        AppIcon::NavBoard
    };
    let title = model::tools_title(lines);
    let failed = model::failures(lines);
    let pending = lines.iter().any(|l| l.outcome == Outcome::Pending);
    let state = if failed > 0 {
        Some(
            div()
                .flex_none()
                .text_color(c(theme::DANGER))
                .child(trn("ui.talk.turn.failed", failed)),
        )
    } else {
        (!pending).then(|| {
            div()
                .flex_none()
                .child(icon_colored(AppIcon::Check, ICON_SMALL, theme::SUCCESS))
        })
    };
    fold_line(SharedString::from(format!("tools-{seq}")), &title, open)
        .on_click(toggles(reader.tab, Fold::Tools(seq), cx))
        .child(icon_colored(name, ICON, theme::TEXT_SUBTLE))
        .child(div().min_w_0().truncate().child(title.clone()))
        .children(state)
        .child(chevron(open))
}

/// A line which folds or unfolds what is under it.
pub(super) fn fold_line(id: SharedString, name: &str, open: bool) -> Stateful<Div> {
    focusable(
        div()
            .id(id)
            .flex()
            .items_center()
            .gap(px(10.))
            .min_h(px(LINE))
            .min_w_0()
            .rounded(theme::radius_tiny())
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(SharedString::from(name.to_owned()))
            .aria_expanded(open)
            .hover(|s| s.text_color(c(theme::TEXT))),
    )
}

pub(super) fn chevron(open: bool) -> impl IntoElement {
    let name = if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    div().flex_none().child(icon(name, ICON_SMALL))
}

fn verb_icon(verb: Verb) -> AppIcon {
    match verb {
        Verb::Read => AppIcon::Preview,
        Verb::Search => AppIcon::Search,
        Verb::Write => AppIcon::Edit,
        Verb::Run => AppIcon::Terminal,
        Verb::Web => AppIcon::Web,
        Verb::Use => AppIcon::Tool,
    }
}

/// One call: what it does, on what, how it went. A click shows what it gave back.
fn tool(reader: &Reader, line: &ToolLine, cx: &mut Context<Shell>) -> Div {
    let fold = Fold::Line(line.seq);
    let open = line.detail.is_some() && reader.is_open(fold);
    let failed = line.outcome == Outcome::Failed;
    let color = if failed {
        theme::DANGER
    } else {
        theme::TEXT_SUBTLE
    };
    let name = SharedString::from(format!("tool-{}", line.seq));
    let sign = |text: String, color: theme::Color| {
        div()
            .flex_none()
            .font_family(theme::mono())
            .text_size(theme::text_meta())
            .text_color(c(color))
            .child(text)
    };
    let mark = if line.outcome == Outcome::Pending && reader.working {
        spinner(SharedString::from(format!("tool-runs-{}", line.seq))).into_any_element()
    } else {
        icon_colored(verb_icon(line.verb), ICON_SMALL, color).into_any_element()
    };
    let row = if line.detail.is_some() {
        fold_line(name, &format!("{} {}", line.verb.text(), line.what), open)
            .on_click(toggles(reader.tab, fold, cx))
    } else {
        div()
            .id(name)
            .flex()
            .items_center()
            .gap(px(10.))
            .min_h(px(LINE))
            .min_w_0()
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT_SUBTLE))
    };
    let row = row
        .child(div().flex_none().child(mark))
        .child(div().flex_none().child(line.verb.text()))
        .child(
            div()
                .min_w_0()
                .truncate()
                .font_family(theme::mono())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(line.what.clone()),
        )
        .children((line.added > 0).then(|| sign(format!("+{}", line.added), theme::SUCCESS_TEXT)))
        .children((line.removed > 0).then(|| sign(format!("−{}", line.removed), theme::DANGER)))
        .child(div().flex_1())
        .children(line.note().map(|note| {
            div()
                .flex_none()
                .text_size(theme::text_meta())
                .text_color(c(color))
                .child(note)
        }))
        .children(line.detail.is_some().then(|| chevron(open)));
    let detail = line.detail.as_ref().filter(|_| open);
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .child(row)
        .children(detail.map(|detail| match detail {
            Detail::Text { command, text } => output(line.seq, command.as_deref(), text, failed),
            Detail::Changes { path, lines } => changes(reader, line.seq, path, lines, cx),
        }))
}

fn detail_box(id: String) -> Stateful<Div> {
    div()
        .id(SharedString::from(id))
        .ml(px(24.))
        .mt_1()
        .mb_2()
        .max_h(px(DETAIL_HEIGHT))
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE_SOFT))
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .line_height(px(20.))
}

fn output(seq: u64, command: Option<&str>, text: &str, failed: bool) -> AnyElement {
    let color = if failed {
        theme::DANGER
    } else {
        theme::TEXT_STRONG_MUTED
    };
    detail_box(format!("output-{seq}"))
        .overflow_y_scroll()
        .px_3()
        .py_2()
        .children(command.map(|command| {
            div()
                .pb_2()
                .text_color(c(theme::TEXT))
                .child(selectable(format!("command-{seq}"), command.to_owned()))
        }))
        .child(selectable(format!("result-{seq}"), text.to_owned()).text_color(c(color)))
        .into_any_element()
}

fn changes(
    reader: &Reader,
    seq: u64,
    path: &str,
    lines: &[DiffLine],
    cx: &mut Context<Shell>,
) -> AnyElement {
    let colors = reader.page().reading.colors(seq, path, lines);
    colors.start(cx);
    detail_box(format!("changes-{seq}"))
        .overflow_scroll()
        .py_1()
        .child(
            // As wide as its longest line, so the colour behind each line goes to the end.
            div()
                .flex()
                .flex_col()
                .min_w_full()
                .children(lines.iter().enumerate().map(|(ix, line)| {
                    let (bg, fg) = diff_colors(line.kind);
                    div()
                        .flex()
                        .flex_none()
                        .h(px(20.))
                        .min_w_full()
                        .pr_3()
                        .items_center()
                        .whitespace_nowrap()
                        .when(line.kind != honeypot_client::DiffKind::Context, |row| {
                            row.bg(c(bg))
                        })
                        .child(
                            div()
                                .flex()
                                .flex_none()
                                .justify_center()
                                .w(px(30.))
                                .text_color(c(fg))
                                .child(diff_sign(line.kind)),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_color(c(theme::TEXT))
                                .child(colors.text(ix, &line.text)),
                        )
                })),
        )
        .into_any_element()
}
