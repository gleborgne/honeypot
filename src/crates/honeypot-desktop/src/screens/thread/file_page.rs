//! The tab of a file: what the task changed in it, or the whole file. A Markdown file also reads
//! as a page and is written here (`file_editor`); for the others the pen is in the editor of the
//! human, one click away.

use std::rc::Rc;

use gpui_kit::*;
use honeypot_core::TaskId;

use super::file_editor;
use super::page_parts::PAGE_SIDE;
use crate::app::Shell;
use crate::code_colors::CodeColors;
use crate::screens::machine_notice;
use honeypot_client::{DiffData, DiffKind, DiffLine, FileContent, PlaceKind, TaskPlace};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::markdown::markdown_file;
use honeypot_ui::theme::{self, c};
use honeypot_ui::view_switch::segmented;
use honeypot_view::markdown_file as model;
use honeypot_view::source;
use honeypot_view::tabs::Tab;
use honeypot_view::viewmodel::{diff_colors, diff_sign, diff_totals};

/// What the tab of a file read, ready to draw.
#[derive(Default)]
pub struct Source {
    content: Option<FileContent>,
    lines: Rc<Vec<DiffLine>>,
    line_colors: Rc<CodeColors>,
    diff: Option<DiffData>,
    changes: Rc<Vec<DiffLine>>,
    change_colors: Rc<CodeColors>,
    /// A Markdown file, read as a page.
    page: bool,
    /// What the human chose; `None`: the changes when there are some.
    chosen: Option<Shown>,
    scroll: UniformListScrollHandle,
    /// The line a document sent the human to, from 0.
    lit: Option<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Changes,
    /// The page of a Markdown file; the lines of another one.
    Read,
    Lines,
}

impl Source {
    fn has_changes(&self) -> bool {
        !self.changes.is_empty()
    }

    fn shown(&self) -> Shown {
        match self.chosen {
            Some(Shown::Changes) | None if self.has_changes() => Shown::Changes,
            Some(Shown::Lines) => Shown::Lines,
            _ if self.page => Shown::Read,
            _ => Shown::Lines,
        }
    }

    pub(super) fn content(&self) -> Option<&FileContent> {
        self.content.as_ref()
    }

    pub(super) fn text(&self) -> Option<&str> {
        match &self.content {
            Some(FileContent::Text { text }) => Some(text),
            _ => None,
        }
    }

    /// Another task is open: the text is read again when the human comes back.
    pub(super) fn forget(&mut self) {
        self.content = None;
        self.lines = Rc::default();
        self.line_colors = Rc::default();
        self.diff = None;
        self.changes = Rc::default();
        self.change_colors = Rc::default();
    }

    pub(super) fn show_whole(&mut self) {
        self.chosen = Some(Shown::Read);
        self.lit = None;
    }

    /// The whole file, with this line in the middle of the page.
    pub(super) fn show_line(&mut self, line: u32) {
        let at = line.saturating_sub(1) as usize;
        self.chosen = Some(Shown::Lines);
        self.lit = Some(at);
        self.scroll.scroll_to_item(at, ScrollStrategy::Center);
    }
}

/// Reads the file and its changes.
pub(super) fn read(shell: &mut Shell, task: &TaskId, tab: &Tab, place: &str, path: &str) {
    let client = shell.store.at(task).client.clone();
    let content = shell.store.keep(client.file(task, place, path));
    let diff = shell.store.keep(client.file_diff(task, place, path));
    let source = &mut shell.thread.page_mut(tab).source;
    let mut moved = false;
    if content.is_some() && content != source.content {
        source.lines = Rc::new(match &content {
            Some(FileContent::Text { text }) => source::file_lines(text),
            _ => Vec::new(),
        });
        source.line_colors = Rc::new(CodeColors::of_file(path, &source.lines));
        moved = true;
        source.page =
            matches!(&content, Some(FileContent::Text { text }) if model::is_page(path, text));
        source.content = content;
    }
    if diff.is_some() && diff != source.diff {
        source.changes = Rc::new(diff.as_ref().map(source::changed_lines).unwrap_or_default());
        source.diff = diff;
        moved = true;
    }
    if moved {
        let colors = CodeColors::of_changes(path, &source.changes, &source.lines);
        source.change_colors = Rc::new(colors);
    }
}

pub(super) fn render(
    shell: &Shell,
    tab: &Tab,
    place: &str,
    path: &str,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let kept = shell.thread.page(tab);
    let source = &kept.source;
    let shown = source.shown();
    let page = div().flex().flex_col().size_full();
    let page = file_editor::on_keys(page, tab, cx).child(head(shell, tab, place, path, cx));
    if let Some(draft) = &kept.draft {
        let page = page.children(file_editor::conflict(shell, tab, draft, cx));
        return match file_editor::preview(draft, cx) {
            Some(text) => page.child(read_page(shell, tab, place, path, text)),
            None => page.child(file_editor::field(draft, path)),
        }
        .into_any_element();
    }
    // Both come together: showing the whole file first, then its changes, would jump.
    let (Some(content), Some(_)) = (&source.content, &source.diff) else {
        return page.into_any_element();
    };
    let say = |text: SharedString| empty_state_icon(AppIcon::FileRead, text).into_any_element();
    let body = match (shown, content) {
        (Shown::Changes, _) => lines(tab, source, &source.changes, &source.change_colors, cx),
        (_, FileContent::Text { text }) if text.is_empty() => say(tr("ui.thread.file.empty")),
        (Shown::Read, FileContent::Text { text }) => {
            read_page(shell, tab, place, path, model::for_editor(text)).into_any_element()
        }
        (Shown::Lines, FileContent::Text { .. }) => {
            lines(tab, source, &source.lines, &source.line_colors, cx)
        }
        (_, FileContent::Binary) => say(tr("ui.thread.file.binary")),
        (_, FileContent::TooLarge { size }) => {
            let size = format!("{:.1}", *size as f64 / 1_000_000.);
            say(trf("ui.thread.file.too_large", &[("size", size)]))
        }
        (_, FileContent::Missing) => say(tr("ui.thread.file.missing")),
    };
    let body = (shell.veils).turning(
        "file-shows",
        std::mem::discriminant(&shown),
        theme::SURFACE,
        body,
    );
    page.child(body).into_any_element()
}

/// A Markdown text as a page, its images read from the place.
fn read_page(shell: &Shell, tab: &Tab, place: &str, path: &str, text: String) -> Stateful<Div> {
    let id = super::panes::tab_id(tab);
    let place = shell.thread.places.iter().find(|p| p.id == place);
    // The same path on this computer is another copy.
    let here = shell.open_machine().is_none();
    let dir = place.filter(|_| here).map(|p| p.path.clone());
    let path = path.to_owned();
    let view = markdown_file(SharedString::from(format!("{id}-text")), text)
        .selectable(true)
        .text_size(theme::text_lead())
        .image_source(move |uri: &SharedUri| {
            match dir
                .as_ref()
                .and_then(|dir| model::image_here(dir, &path, uri.as_ref()))
            {
                Some(file) => ImageSource::from(file),
                None => ImageSource::from(uri.clone()),
            }
        });
    div()
        .id(SharedString::from(format!("{id}-read")))
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&shell.thread.page(tab).scroll)
        .child(
            div()
                .max_w(px(760. + 2. * PAGE_SIDE))
                .min_w_0()
                .px(px(PAGE_SIDE))
                .py_5()
                .child(view),
        )
}

fn head(shell: &Shell, tab: &Tab, place: &str, path: &str, cx: &mut Context<Shell>) -> Div {
    let kept = shell.thread.page(tab);
    let source = &kept.source;
    let place = shell.thread.places.iter().find(|p| p.id == place);
    let line = place.map(place_line);
    let count = source.diff.as_ref().map(diff_totals);
    let count = count.filter(|n| n.added + n.removed > 0).map(|n| {
        div()
            .flex()
            .flex_none()
            .gap_1p5()
            .font_family(theme::mono())
            .text_size(theme::text_secondary())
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
    let mut views = Vec::new();
    if source.has_changes() {
        views.push((Shown::Changes, AppIcon::Diff, tr("ui.thread.file.changes")));
    }
    if source.page {
        views.push((Shown::Read, AppIcon::FileRead, tr("ui.thread.file.read")));
        views.push((Shown::Lines, AppIcon::YamlView, tr("ui.thread.file.text")));
    } else {
        views.push((Shown::Lines, AppIcon::FileRead, tr("ui.thread.file.whole")));
    }
    let switch = (views.len() > 1).then(|| {
        segmented(
            "file-shown",
            source.shown(),
            &views,
            cx,
            move |this: &mut Shell, shown, _, cx| {
                let source = &mut this.thread.page_mut(&page).source;
                source.chosen = Some(shown);
                source.scroll = UniformListScrollHandle::default();
                source.lit = None;
                cx.notify();
            },
        )
    });
    let edits = tab.clone();
    let writable = source.text().is_some_and(|t| model::is_writable(path, t));
    let edit = writable.then(|| {
        button_with_icon(
            "file-edit",
            AppIcon::Edit,
            tr("ui.thread.file.edit"),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            file_editor::start(this, &edits, window, cx);
        }))
    });
    let gone = matches!(source.content, None | Some(FileContent::Missing));
    let here = machine_notice::open_place(shell).is_none();
    let open = place.filter(|_| here && !gone).map(|place| {
        let (dir, path) = (place.path.clone(), path.to_owned());
        square_button(
            "file-open",
            AppIcon::External,
            vec![tr("ui.thread.file.open")],
            SquareKind::Outline,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.store.error = crate::opener::open_file_in_ide(&dir, &path)
                .err()
                .map(Into::into);
            cx.notify();
        }))
    });
    let tools: Vec<AnyElement> = match &kept.draft {
        Some(draft) => file_editor::controls(tab, draft, cx),
        None => [
            count.map(IntoElement::into_any_element),
            switch.map(IntoElement::into_any_element),
            edit.map(IntoElement::into_any_element),
            open.map(IntoElement::into_any_element),
        ]
        .into_iter()
        .flatten()
        .collect(),
    };
    page_head(path.to_owned().into(), line, tools)
}

/// "Worktree fix/login", with its icon.
pub(super) fn place_line(place: &TaskPlace) -> Div {
    let (name, key) = match place.kind {
        PlaceKind::Project => (AppIcon::Folder, "ui.thread.file.project"),
        PlaceKind::Worktree => (AppIcon::Branch, "ui.thread.file.worktree"),
    };
    div()
        .flex()
        .min_w_0()
        .items_center()
        .gap_1p5()
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(icon(name, ICON_SMALL))
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(trf(key, &[("name", place.name.clone())])),
        )
}

/// The head of a page about a file or a folder.
pub(super) fn page_head(title: SharedString, line: Option<Div>, tools: Vec<AnyElement>) -> Div {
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
                        .font_family(theme::mono())
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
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
                .children(tools),
        )
}

fn lines(
    tab: &Tab,
    source: &Source,
    lines: &Rc<Vec<DiffLine>>,
    colors: &Rc<CodeColors>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    colors.start(cx);
    let (rows, colors) = (lines.clone(), colors.clone());
    let lit = source.lit.filter(|_| source.shown() == Shown::Lines);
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
                .filter_map(|ix| {
                    let row = line_view(rows.get(ix)?, colors.text(ix, &rows[ix].text));
                    Some(if lit == Some(ix) {
                        row.bg(c(theme::RUNNING).opacity(0.18))
                    } else {
                        row
                    })
                })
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
    .font_family(theme::mono())
    .text_size(theme::text_log());
    list.into_any_element()
}

fn line_view(line: &DiffLine, text: StyledText) -> Div {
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
        return row.pl(px(80.)).child(text);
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
    .child(div().flex_none().text_color(c(theme::TEXT)).child(text))
}
