//! The tab of a document: its head (version, author, what can be done), then what to know first and
//! its text, with the outline at the side when there is room.

use std::hash::{DefaultHasher, Hash, Hasher};

use gpui_kit::*;
use jiff::Timestamp;

use super::file_editor;
use super::page_parts::PAGE_SIDE;
use super::{
    document_compare, document_items, document_notes, document_popup, document_remarks_view,
    document_state, document_text, document_top, open_tab, reload,
};
use crate::app::Shell;
use crate::screens::context_menu::{by_right_click, placed};
use crate::screens::cut_notice::{named, open_is_quiet, writing_icon};
use crate::screens::menu_keys::MenuFocus;
use crate::screens::pickers::{DocumentMenu, Menu, below, menu_box, menu_row, menu_title, toggle};
use honeypot_client::board::DocumentDetail;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::documents::{Header, compared_outline, comparing, header, version_lines};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::author_name;

/// The text never gets wider.
const ARTICLE: f32 = 720.;
const OUTLINE: f32 = 150.;
/// Between the text and its outline.
const APART: f32 = 36.;
/// From this width the outline has its place.
const WIDE: f32 = 960.;

/// `width`: the one of the pane.
pub(super) fn document(
    shell: &mut Shell,
    row: &Row,
    name: &str,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let tab = Tab::Document(name.to_owned());
    let page = shell.thread.page_mut(&tab);
    page.paper.focus.get_or_insert_with(|| cx.focus_handle());
    page.paper.menu.get_or_insert_with(|| MenuFocus::new(cx));
    document_state::settle(shell, &tab, name, window, cx);
    file_editor::follow(shell, &tab, window, cx);
    let shell = &*shell;
    let view = div().relative().flex().flex_col().size_full();
    let view = file_editor::on_keys(view, &tab, cx).child(head(shell, &tab, name, cx));
    if let Some(draft) = &shell.thread.page(&tab).draft {
        let page = view.children(file_editor::conflict(shell, &tab, draft, cx));
        return match file_editor::preview(draft, cx) {
            Some(text) => page.child(preview(shell, &tab, text, cx)),
            None => page.child(file_editor::field(draft, name)),
        }
        .into_any_element();
    }
    let said = document_popup::said(shell, &tab, cx);
    let said = said.or_else(|| document_remarks_view::said(shell, &tab, cx));
    // The version or the comparison that the person asked for, not the one that arrives.
    let paper = &shell.thread.page(&tab).paper;
    let shows = (paper.shown, paper.compare);
    let body = body(shell, row, &tab, width, window, cx);
    let body = (shell.veils).turning("document-shows", shows, theme::SURFACE, body);
    let text = div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(body)
        .children(said);
    view.child(text)
        .children(document_remarks_view::bar(shell, &tab, cx))
        .into_any_element()
}

/// Compares the version on screen with another one; `None`: back to its text.
pub(super) fn compare(shell: &mut Shell, tab: &Tab, with: Option<u32>, cx: &mut Context<Shell>) {
    let page = shell.thread.page_mut(tab);
    page.paper.compare_with(with);
    page.scroll.set_offset(point(px(0.), px(0.)));
    reload(shell);
    cx.notify();
}

/// Opens a document on the version a link names.
pub(crate) fn open_at(shell: &mut Shell, name: &str, version: u32, cx: &mut Context<Shell>) {
    let tab = Tab::Document(name.to_owned());
    super::open_tab(shell, tab.clone(), cx);
    show_version(shell, &tab, version, cx);
}

/// Opens its last version from the top, where its questions are.
pub(super) fn open_to_decide(shell: &mut Shell, name: &str, cx: &mut Context<Shell>) {
    let tab = Tab::Document(name.to_owned());
    super::open_tab(shell, tab.clone(), cx);
    let last = shell.thread.documents.iter().find(|d| d.name == name);
    match last.map(|document| document.version) {
        Some(version) => show_version(shell, &tab, version, cx),
        None => shell
            .thread
            .page(&tab)
            .scroll
            .set_offset(point(px(0.), px(0.))),
    }
}

pub(super) fn show_version(shell: &mut Shell, tab: &Tab, version: u32, cx: &mut Context<Shell>) {
    let page = shell.thread.page_mut(tab);
    page.paper.show(version);
    page.scroll.set_offset(point(px(0.), px(0.)));
    reload(shell);
    cx.notify();
}

// ---------------------------------------------------------------- the head

fn head(shell: &Shell, tab: &Tab, name: &str, cx: &mut Context<Shell>) -> Div {
    let page = shell.thread.page(tab);
    let paper = &page.paper;
    let listed = shell.thread.documents.iter().find(|d| d.name == name);
    let detail = document_state::shown(shell, tab).or(page.document.as_ref());
    let title = detail
        .map(|d| &d.summary)
        .or(listed)
        .map_or_else(|| name.to_owned(), |d| d.title.clone());
    let title = div()
        .min_w_0()
        .font_family(theme::display())
        .text_size(theme::text_page_title())
        .font_weight(FontWeight::SEMIBOLD)
        .child(title);
    let view = div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_x_3()
        .gap_y_2()
        .min_h(px(64.))
        .px(px(PAGE_SIDE))
        .py(px(12.))
        .border_b_1()
        .border_color(c(theme::BORDER));
    let Some(detail) = detail else {
        return view.child(title);
    };
    let tools = div()
        .flex()
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_1()
        .ml_auto();
    if let Some(draft) = &page.draft {
        return view.child(title).child(
            tools
                .gap_3()
                .children(file_editor::controls(tab, draft, cx)),
        );
    }
    let cut = open_is_quiet(shell);
    let said = header(
        detail,
        &paper.versions,
        paper.stale,
        false,
        Timestamp::now(),
    );
    let mut tools = tools.child(versions(shell, tab, detail, &said, cx));
    let mut facts = div().flex().flex_wrap().gap_x_2();
    let heading = div().min_w_0().flex().flex_col().child(title);
    if let (Some(with), Some(compared)) = (paper.compare, paper.compared()) {
        let words = comparing(detail, with, compared, None);
        let out = tab.clone();
        let leave = low(button_with_icon(
            "document-leave-compare",
            AppIcon::Close,
            words.leave,
            BtnKind::Secondary,
        ))
        .on_click(cx.listener(move |shell, _, _, cx| compare(shell, &out, None, cx)));
        return view
            .child(heading.child(meta(words.text)))
            .child(tools.child(leave));
    }
    if let Some(old) = &said.old {
        let (back, newest) = (tab.clone(), old.newest);
        let go = low(button(
            "document-newest",
            old.go.clone(),
            BtnKind::Secondary,
        ))
        .on_click(cx.listener(move |shell, _, _, cx| show_version(shell, &back, newest, cx)));
        facts = facts.child(meta(old.text.clone()).text_color(c(theme::TEXT)));
        tools = tools.child(go);
    } else {
        facts = facts
            .children((!said.signed.is_empty()).then(|| meta(said.signed.clone())))
            .children(said.stale.clone().map(meta));
    }
    let edit = said.edit.clone().map(|label| {
        let tab = tab.clone();
        let button = icon_button_lines(
            "document-edit",
            AppIcon::Edit,
            named(label.into(), cut),
            IconBtnKind::Ghost,
        );
        writing_icon(button, cut, cx, move |shell, window, cx| {
            file_editor::start(shell, &tab, window, cx);
        })
    });
    let view = by_right_click(view, menu_of(tab, DocumentMenu::More), cx);
    view.child(heading.child(facts)).child(
        tools
            .child(other_version(shell, tab, detail, cx))
            .children(edit)
            .child(more(shell, tab, detail, cx)),
    )
}

fn meta(text: String) -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text)
}

fn menu_of(tab: &Tab, menu: DocumentMenu) -> Menu {
    let mut hasher = DefaultHasher::new();
    tab.hash(&mut hasher);
    Menu::Document(hasher.finish(), menu)
}

/// Opens or closes a menu of the head. The keyboard goes to its first line: a menu is drawn last,
/// so Tab from its button would go through the whole page first.
fn opens(
    shell: &Shell,
    tab: &Tab,
    menu: Menu,
    button: Stateful<Div>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let handles = shell.thread.page(tab).paper.menu.clone();
    let open = shell.open_menu == Some(menu);
    // One handle for the three buttons: the one whose menu is open has it, and keeps it after.
    let last = shell.thread.page(tab).paper.menu_last == Some(menu);
    let back = handles.as_ref().filter(|_| open || last);
    let button = match back {
        Some(focus) => button.track_focus(&focus.button),
        None => button,
    };
    let tab = tab.clone();
    button.on_click(cx.listener(move |shell, _, window, cx| {
        toggle(shell, menu, cx);
        shell.thread.page_mut(&tab).paper.menu_last = Some(menu);
        if let Some(focus) = handles.as_ref().filter(|_| shell.open_menu.is_some()) {
            window.focus(&focus.first, cx);
        }
    }))
}

fn menu_keys(shell: &Shell, tab: &Tab, list: Stateful<Div>, cx: &Context<Shell>) -> Stateful<Div> {
    match &shell.thread.page(tab).paper.menu {
        Some(focus) => focus.list(list, cx),
        None => list,
    }
}

/// "Version 3", and the list of the others.
fn versions(
    shell: &Shell,
    tab: &Tab,
    detail: &DocumentDetail,
    said: &Header,
    cx: &mut Context<Shell>,
) -> Div {
    let menu = menu_of(tab, DocumentMenu::Versions);
    let open = shell.open_menu == Some(menu);
    let button = low(button(
        "document-version",
        said.version.clone(),
        BtnKind::Secondary,
    ))
    .child(icon(AppIcon::ChevronDown, ICON_SMALL))
    .gap_2()
    .aria_expanded(open);
    let button = opens(shell, tab, menu, button, cx);
    let list = open.then(|| {
        let title = tr("ui.document.versions");
        let list = version_menu(shell, tab, detail, title, None, cx);
        below(list, false).top(px(34.))
    });
    div().relative().flex_none().child(button).children(list)
}

/// The versions, one a line. `skip`: compares with the one picked, instead of showing it.
fn version_menu(
    shell: &Shell,
    tab: &Tab,
    detail: &DocumentDetail,
    title: SharedString,
    skip: Option<u32>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let paper = &shell.thread.page(tab).paper;
    let mut list = menu_box("document-versions")
        .role(Role::Menu)
        .aria_label(title.clone())
        .child(menu_title(title));
    // As the box above the text: what the human had read before they opened this version.
    let mut before = detail.clone();
    before.summary.read_version = paper.since.or(detail.summary.read_version);
    let lines = version_lines(&paper.versions, &before, Timestamp::now());
    let mut lines = lines.into_iter().filter(|l| skip != Some(l.version));
    let mut empty = true;
    let mut first = paper.menu.as_ref().map(|focus| focus.first.clone());
    for line in lines.by_ref() {
        empty = false;
        let (tab, version) = (tab.clone(), line.version);
        let on = line.shown && skip.is_none();
        let row = menu_row(format!("version-{version}"), line.title, String::new(), on)
            .flex_col()
            .items_start()
            .gap_0()
            .child(meta(line.detail).font_weight(FontWeight::NORMAL))
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.open_menu = None;
                match skip {
                    Some(_) => compare(shell, &tab, Some(version), cx),
                    None => show_version(shell, &tab, version, cx),
                }
            }));
        list = list.child(match first.take() {
            Some(first) => row.track_focus(&first),
            None => row,
        });
    }
    if empty {
        list = list.child(muted(tr("ui.document.one_version")).px_2().pb_2());
    }
    menu_keys(shell, tab, list, cx)
}

fn other_version(
    shell: &Shell,
    tab: &Tab,
    detail: &DocumentDetail,
    cx: &mut Context<Shell>,
) -> Div {
    let menu = menu_of(tab, DocumentMenu::Compare);
    let label = tr("ui.document.compare_other");
    let button = icon_button(
        "document-compare",
        AppIcon::Compare,
        label.clone(),
        IconBtnKind::Ghost,
    );
    let button = opens(shell, tab, menu, button, cx);
    let list = (shell.open_menu == Some(menu)).then(|| {
        let shown = Some(detail.shown_version);
        below(version_menu(shell, tab, detail, label, shown, cx), true).top(px(38.))
    });
    div().relative().flex_none().child(button).children(list)
}

/// What is not worth an icon: the notes of the human, the conversation of the author.
fn more(shell: &Shell, tab: &Tab, detail: &DocumentDetail, cx: &mut Context<Shell>) -> Div {
    let menu = menu_of(tab, DocumentMenu::More);
    let label = tr("ui.document.more");
    let button = icon_button(
        "document-more",
        AppIcon::More,
        label.clone(),
        IconBtnKind::Ghost,
    );
    let button = opens(shell, tab, menu, button, cx);
    let list = (shell.open_menu == Some(menu)).then(|| {
        let by = &detail.summary.updated_by;
        let notes = tr("ui.document.my_notes").to_string();
        let mine = menu_row("document-notes".into(), notes, String::new(), false).on_click(
            cx.listener(|shell, _, _, cx| {
                shell.open_menu = None;
                document_notes::open(shell, cx);
            }),
        );
        let mine = match &shell.thread.page(tab).paper.menu {
            Some(focus) => mine.track_focus(&focus.first),
            None => mine,
        };
        let mut list = menu_box("document-actions")
            .role(Role::Menu)
            .aria_label(label)
            .child(mine);
        if let Some(agent) = by.actor.agent().cloned() {
            let who = trf("ui.document.author", &[("who", author_name(by))]);
            let row = menu_row("document-author".into(), who.into(), String::new(), false);
            list = list.child(row.on_click(cx.listener(move |shell, _, _, cx| {
                shell.open_menu = None;
                open_tab(shell, Tab::Agent(agent.clone()), cx);
            })));
        }
        let list = menu_keys(shell, tab, list, cx);
        placed(shell, menu, list, Some(px(38.)))
    });
    div().relative().flex_none().child(button).children(list)
}

// ---------------------------------------------------------------- the text

fn loading(text: SharedString) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .p(px(PAGE_SIDE))
        .child(spinner("document-loading"))
        .child(muted(text))
}

fn body(
    shell: &Shell,
    row: &Row,
    tab: &Tab,
    width: f32,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Div {
    let page = shell.thread.page(tab);
    let paper = &page.paper;
    let of = |version: u32| {
        let version = [("version", version.to_string())];
        loading(trf("ui.document.loading_version", &version))
    };
    let Some(detail) = document_state::shown(shell, tab) else {
        return match paper.shown {
            Some(version) => of(version),
            None => loading(tr("ui.project.loading")),
        };
    };
    let mut article = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .max_w(px(ARTICLE))
        .gap(px(26.));
    let remarks = paper.compare.is_none() && !paper.remarks.list.is_empty();
    let titles = if let Some(with) = paper.compare {
        let Some(compared) = paper.compared() else {
            return of(with);
        };
        article = article
            .child(document_top::compared(&comparing(
                detail, with, compared, None,
            )))
            .child(document_compare::text(shell, tab, compared, cx));
        compared_outline(compared)
    } else {
        article = article
            .children(document_top::top(shell, tab, detail, cx))
            .children(document_items::items(shell, tab, &row.task.id, detail, cx))
            .children(document_remarks_view::start(shell, tab))
            .child(document_text::text(
                shell,
                tab,
                remarks && width < WIDE,
                window,
                cx,
            ));
        paper
            .sheet
            .as_ref()
            .map(|s| s.outline.clone())
            .unwrap_or_default()
    };
    let titles: Vec<String> = titles.into_iter().map(|title| title.text).collect();
    let wide = width >= WIDE && (remarks || !titles.is_empty());
    let cards = wide && remarks && (titles.is_empty() || !paper.remarks.outline);
    let aside = if remarks {
        document_remarks_view::CARDS
    } else {
        OUTLINE
    };
    let side = wide.then(|| {
        let room = width - 2. * PAGE_SIDE - aside - APART;
        let article = room.min(ARTICLE);
        // The whole is centred; the outline stays while the text scrolls.
        let left = PAGE_SIDE + (room - article) / 2. + article + APART;
        let choice =
            remarks.then(|| document_remarks_view::choice(shell, tab, !titles.is_empty(), cx));
        let outline = (!cards).then(|| document_text::outline(shell, tab, &titles, cx));
        let side = div()
            .absolute()
            .top(px(if remarks { 0. } else { PAGE_SIDE }))
            .left(px(left))
            .flex()
            .flex_col()
            .gap(px(12.))
            .children(choice);
        // Over the cards, only the choice: the rest of the column takes the clicks.
        match outline.flatten() {
            Some(outline) => side
                .bottom(px(PAGE_SIDE))
                .child(div().flex_1().min_h_0().child(outline)),
            None => side,
        }
    });
    let scroll = div()
        .id("document-scroll")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&page.scroll)
        .child(
            div()
                .flex()
                .flex_none()
                .items_start()
                .justify_center()
                .gap(px(APART))
                .px(px(PAGE_SIDE))
                .pt(px(PAGE_SIDE))
                // The last line stays readable above what a gesture says.
                .pb(px(72.))
                .child(article)
                .children(wide.then(|| match cards {
                    true => document_remarks_view::column(shell, tab, cx),
                    false => div().flex_none().w(px(aside)),
                })),
        );
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .child(scroll)
        .children(side)
}

/// What is being written, as it will read.
fn preview(shell: &Shell, tab: &Tab, text: String, cx: &mut Context<Shell>) -> Stateful<Div> {
    let view = honeypot_ui::markdown::markdown("document-preview", text);
    div()
        .id("document-preview-scroll")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&shell.thread.page(tab).scroll)
        .child(
            div()
                .flex()
                .justify_center()
                .px(px(PAGE_SIDE))
                .py(px(PAGE_SIDE))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .max_w(px(ARTICLE))
                        .child(super::document_links::dressed(view, shell, cx)),
                ),
        )
}
