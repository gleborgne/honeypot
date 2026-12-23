//! The tab of a file: what the task changed in it, or the whole file. To read only: the pen is in
//! the editor of the human, one click away.

use std::rc::Rc;

use gpui_kit::*;
use honeypot_core::TaskId;

use super::page_parts::PAGE_SIDE;
use crate::app::Shell;
use honeypot_client::{DiffData, DiffKind, DiffLine, FileContent, PlaceKind};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::segmented;
use honeypot_view::source;
use honeypot_view::tabs::Tab;
use honeypot_view::viewmodel::{diff_colors, diff_sign, diff_totals};

/// What the tab of a file read, ready to draw.
#[derive(Default)]
pub struct Source {
    content: Option<FileContent>,
    lines: Rc<Vec<DiffLine>>,
    diff: Option<DiffData>,
    changes: Rc<Vec<DiffLine>>,
    /// What the human chose; `None`: the changes when there are some.
    whole: Option<bool>,
    scroll: UniformListScrollHandle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Changes,
    Whole,
}

impl Source {
    fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }

    fn shown(&self) -> Shown {
        if self.has_changes() && !self.whole.unwrap_or(false) {
            Shown::Changes
        } else {
            Shown::Whole
        }
    }

    /// Another task is open: the text is read again when the human comes back.
    pub(super) fn forget(&mut self) {
        self.content = None;
        self.lines = Rc::default();
        self.diff = None;
        self.changes = Rc::default();
    }

    pub(super) fn show_whole(&mut self) {
        self.whole = Some(true);
    }
}

/// Reads the file and its changes.
pub(super) fn read(shell: &mut Shell, task: &TaskId, tab: &Tab, place: &str, path: &str) {
    let client = shell.store.client.clone();
    let content = shell.store.keep(client.file(task, place, path));
    let diff = shell.store.keep(client.file_diff(task, place, path));
    let source = &mut shell.thread.page_mut(tab).source;
    if content.is_some() && content != source.content {
        source.lines = Rc::new(match &content {
            Some(FileContent::Text { text }) => source::file_lines(text),
            _ => Vec::new(),
        });
        source.content = content;
    }
    if diff.is_some() && diff != source.diff {
        source.changes = Rc::new(diff.as_ref().map(source::changed_lines).unwrap_or_default());
        source.diff = diff;
    }
}

pub(super) fn render(
    shell: &Shell,
    tab: &Tab,
    place: &str,
    path: &str,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let source = &shell.thread.page(tab).source;
    let shown = source.shown();
    let page = div()
        .flex()
        .flex_col()
        .size_full()
        .child(head(shell, tab, place, path, cx));
    // Both come together: showing the whole file first, then its changes, would jump.
    let (Some(content), Some(_)) = (&source.content, &source.diff) else {
        return page.into_any_element();
    };
    let say = |text: SharedString| empty_state_icon(AppIcon::FileRead, text).into_any_element();
    let body = match (shown, content) {
        (Shown::Changes, _) => lines(tab, source, &source.changes, cx),
        (Shown::Whole, FileContent::Text { text }) if text.is_empty() => {
            say(tr("ui.thread.file.empty"))
        }
        (Shown::Whole, FileContent::Text { .. }) => lines(tab, source, &source.lines, cx),
        (Shown::Whole, FileContent::Binary) => say(tr("ui.thread.file.binary")),
        (Shown::Whole, FileContent::TooLarge { size }) => {
            let size = format!("{:.1}", *size as f64 / 1_000_000.);
            say(trf("ui.thread.file.too_large", &[("size", size)]))
        }
        (Shown::Whole, FileContent::Missing) => say(tr("ui.thread.file.missing")),
    };
    page.child(body).into_any_element()
}

fn head(shell: &Shell, tab: &Tab, place: &str, path: &str, cx: &mut Context<Shell>) -> Div {
    let source = &shell.thread.page(tab).source;
    let place = shell.thread.places.iter().find(|p| p.id == place);
    let line = place.map(|place| {
        let (name, key) = match place.kind {
            PlaceKind::Project => (AppIcon::Folder, "ui.thread.file.project"),
            PlaceKind::Worktree => (AppIcon::Branch, "ui.thread.file.worktree"),
        };
        div()
            .flex()
            .min_w_0()
            .items_center()
            .gap_1p5()
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(icon(name, ICON_SMALL))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(trf(key, &[("name", place.name.clone())])),
            )
    });
    let count = source.diff.as_ref().map(diff_totals);
    let count = count.filter(|n| n.added + n.removed > 0).map(|n| {
        div()
            .flex()
            .flex_none()
            .gap_1p5()
            .font_family(theme::MONO)
            .text_size(px(theme::TEXT_SECONDARY))
            .child(
                div()
                    .text_color(c(theme::SUCCESS_TEXT))
                    .child(format!("+{}", n.added)),
            )
            .child(
                div()
                    .text_color(c(theme::DANGER))
                    .child(format!("−{}", n.removed)),
            )
    });
    let page = tab.clone();
    let switch = source.has_changes().then(|| {
        segmented(
            "file-shown",
            source.shown(),
            &[
                (Shown::Changes, AppIcon::Diff, tr("ui.thread.file.changes")),
                (Shown::Whole, AppIcon::FileRead, tr("ui.thread.file.whole")),
            ],
            cx,
            move |this: &mut Shell, shown, _, cx| {
                let source = &mut this.thread.page_mut(&page).source;
                source.whole = Some(shown == Shown::Whole);
                source.scroll = UniformListScrollHandle::default();
                cx.notify();
            },
        )
    });
    let gone = matches!(source.content, None | Some(FileContent::Missing));
    let open = place.filter(|_| !gone).map(|place| {
        let (dir, path) = (place.path.clone(), path.to_owned());
        square_button(
            "file-open",
            AppIcon::External,
            vec![tr("ui.thread.file.open")],
            SquareKind::Outline,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.store.error = crate::opener::open_file_in_ide(&dir, &path).err();
            cx.notify();
        }))
    });
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_x_4()
        .gap_y_2()
        .px(px(PAGE_SIDE))
        .py(px(12.))
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(180.))
                .gap_0p5()
                .child(
                    div()
                        .font_family(theme::MONO)
                        .font_weight(FontWeight::MEDIUM)
                        .child(path.to_owned()),
                )
                .children(line),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_3()
                .min_h(px(TALL))
                .children(count)
                .children(switch)
                .children(open),
        )
}

fn lines(
    tab: &Tab,
    source: &Source,
    lines: &Rc<Vec<DiffLine>>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let rows = lines.clone();
    let id = SharedString::from(format!(
        "{}-{:?}",
        super::panes::tab_id(tab),
        source.shown()
    ));
    let list = uniform_list(
        id,
        lines.len(),
        cx.processor(move |_, range: std::ops::Range<usize>, _, _| {
            range
                .filter_map(|ix| rows.get(ix).map(line_view))
                .collect::<Vec<_>>()
        }),
    )
    .with_width_from_item(source::widest(lines))
    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
    .track_scroll(&source.scroll)
    .flex_1()
    .min_h_0()
    .w_full()
    .py_2()
    .font_family(theme::MONO)
    .text_size(px(theme::TEXT_LOG));
    list.into_any_element()
}

fn line_view(line: &DiffLine) -> Div {
    let (bg, fg) = diff_colors(line.kind);
    let row = div()
        .flex()
        .h(px(21.))
        .w_full()
        .items_center()
        .whitespace_nowrap()
        .px(px(12.))
        .bg(c(bg))
        .text_color(c(fg));
    if line.kind == DiffKind::Hunk {
        return row.pl(px(80.)).child(line.text.clone());
    }
    // A removed line has no place in the file any more.
    let number = line.new_no.map(|n| n.to_string()).unwrap_or_default();
    row.child(
        div()
            .flex()
            .flex_none()
            .justify_end()
            .w(px(40.))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(number),
    )
    .child(
        div()
            .flex()
            .flex_none()
            .justify_center()
            .w(px(28.))
            .child(diff_sign(line.kind)),
    )
    .child(
        div()
            .flex_none()
            .text_color(c(theme::TEXT))
            .child(line.text.clone()),
    )
}
