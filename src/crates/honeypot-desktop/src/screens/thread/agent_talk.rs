//! The blocks of the conversation with an agent: what was asked, the folded work, the answer, the
//! files it wrote, and the pictures alone.

use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::AgentRef;
use jiff::Timestamp;

use super::agent_tools::{chevron, fold_line, pictures_of, tools};
use super::drawers::Drawer;
use super::open_tab;
use super::reading::Jump;
use super::spoken::spoken;
use super::state::Page;
use crate::app::Shell;
use crate::prefs;
use crate::screens::background_row::background_row;
use crate::screens::conversation::{self, DRAWN, Going, SENT};
use honeypot_client::{AttachmentSource, TaskPlace};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{self as model, Fold, Piece, Talk, Turn, Work, WrittenFile};
use honeypot_view::viewmodel::{self, ImageRef};

/// Longest message shown whole, in characters.
const LONG_TEXT: usize = 700;

/// Files listed in the card; the others are in the "Git" section.
const SHOWN_FILES: usize = 8;

/// What the blocks need to draw themselves.
pub(super) struct Reader<'a> {
    pub(super) shell: &'a Shell,
    pub(super) tab: &'a Tab,
    pub(super) agent: &'a AgentRef,
    pub(super) working: bool,
    pub(super) now: Timestamp,
}

impl Reader<'_> {
    pub(super) fn page(&self) -> &Page {
        self.shell.thread.page(self.tab)
    }

    pub(super) fn is_open(&self, fold: Fold) -> bool {
        self.page().reading.opened.contains(&fold)
    }

    /// The folders where the agent works.
    pub(super) fn places(&self) -> Vec<&TaskPlace> {
        let threads = &self.shell.thread;
        let worktree =
            model::find_agent(&threads.runs, self.agent).and_then(|a| a.worktree.as_deref());
        model::agent_places(&threads.places, self.agent, worktree)
    }

    fn stamp(&self, at: Timestamp) -> String {
        model::stamp(at, self.now)
    }

    /// The outline of the block when the search found something in it: black for the match shown.
    pub(super) fn outline(&self, piece: &Piece) -> Option<theme::Color> {
        let reading = &self.page().reading;
        let search = reading.search.as_ref()?;
        if matches!(piece, Piece::Summary { open: true, .. }) {
            return None;
        }
        let shown = reading.hit().is_some_and(|hit| piece.holds(hit.block));
        let found = search.hits.iter().any(|hit| piece.holds(hit.block));
        match (shown, found) {
            (true, _) => Some(theme::TEXT),
            (false, true) => Some(theme::PANE_LINE),
            (false, false) => None,
        }
    }
}

/// A click that folds or unfolds a part of the page.
pub(super) fn toggles(
    tab: &Tab,
    fold: Fold,
    cx: &mut Context<Shell>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let tab = tab.clone();
    cx.listener(move |this: &mut Shell, _: &ClickEvent, _, cx| {
        this.thread.page_mut(&tab).reading.toggle(fold);
        cx.notify();
    })
}

fn meta(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// A message that has just left: as it will be, with its state where the time will be.
pub(super) fn going(reader: &Reader, message: &Going, cx: &mut Context<Shell>) -> AnyElement {
    let id = format!("work-{}", message.id);
    div()
        .flex()
        .flex_col()
        .items_end()
        .gap_1p5()
        .children(
            (!message.text.is_empty())
                .then(|| my_words().child(spoken(reader.shell, id, &message.text, cx))),
        )
        .children(message.images(cx))
        .child(meta(tr("ui.thread.you_sending")))
        .into_any_element()
}

fn my_words() -> Div {
    div()
        .max_w(relative(0.82))
        .px_4()
        .py(px(10.))
        .rounded(theme::radius_section())
        .bg(c(theme::SURFACE_MUTED))
}

pub(super) fn piece_view(
    reader: &Reader,
    turn: Option<&Turn>,
    piece: &Piece,
    cx: &mut Context<Shell>,
) -> AnyElement {
    match piece {
        Piece::New => new_line().into_any_element(),
        Piece::Summary { turn, open } => summary(reader, turn, *open, cx).into_any_element(),
        Piece::Ask(work) | Piece::Step(work) => work_view(reader, work, cx),
        Piece::Answer { work, last } => {
            let words = work_view(reader, work, cx);
            match (last, turn, work) {
                (true, Some(turn), Work::Said { at, .. }) => div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(words)
                    .child(under_answer(reader, turn, *at, cx))
                    .into_any_element(),
                _ => words,
            }
        }
    }
}

/// "New since your last visit", over what the human has not read.
fn new_line() -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(14.))
        .child(
            div()
                .flex_none()
                .text_size(theme::text_meta())
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.talk.new")),
        )
        .child(div().flex_1().h(px(1.)).bg(c(theme::TEXT)))
}

/// "Worked 9 min   5 actions, 1 failed", over a line.
fn summary(reader: &Reader, turn: &Turn, open: bool, cx: &mut Context<Shell>) -> Div {
    // Its start is not read: what is counted here would be wrong.
    let reading = &reader.page().reading;
    let first = reading.turns.get(&turn.seq) == Some(&0);
    let (worked, detail) = match reading.history.older && first && turn.ask.is_none() {
        true => (tr("ui.talk.turn.earlier").to_string(), String::new()),
        false => turn.summary(),
    };
    let name = [worked.as_str(), &detail].join(", ");
    let name = name.trim_end_matches(", ").to_owned();
    div()
        .pb_1()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(
            fold_line(
                SharedString::from(format!("turn-{}", turn.seq)),
                &name,
                open,
            )
            .on_click(toggles(reader.tab, Fold::Turn(turn.seq), cx))
            .child(chevron(open))
            .child(
                div()
                    .flex_none()
                    .text_color(c(theme::TEXT))
                    .font_weight(FontWeight::MEDIUM)
                    .child(worked),
            )
            .child(div().min_w_0().truncate().child(detail)),
        )
}

/// "Copy", and when the agent said it.
fn under_answer(reader: &Reader, turn: &Turn, at: Timestamp, cx: &mut Context<Shell>) -> Div {
    let text = turn
        .answer
        .iter()
        .filter_map(|work| match work {
            Work::Said { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    div()
        .flex()
        .items_center()
        .gap_2()
        // The icon under the first letter of the answer.
        .ml(px(-6.))
        .child(
            icon_button(
                SharedString::from(format!("copy-{}", turn.seq)),
                AppIcon::Copy,
                tr("ui.talk.copy"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            })),
        )
        .child(meta(reader.stamp(at)))
}

fn work_view(reader: &Reader, work: &Work, cx: &mut Context<Shell>) -> AnyElement {
    match work {
        Work::Note { at, note, .. } => div()
            .flex()
            .justify_center()
            .text_center()
            .child(meta(format!("{} · {}", note.text(), reader.stamp(*at))))
            .into_any_element(),
        Work::Order {
            seq,
            at,
            text,
            from,
            ..
        } => {
            let time = reader.stamp(*at);
            let title = match from {
                Some(from) => {
                    let name = model::agent_title(&reader.shell.thread.runs, from);
                    trf("ui.talk.order_from", &[("name", name), ("time", time)])
                }
                None => trf("ui.talk.order", &[("time", time)]),
            };
            div()
                .flex()
                .flex_col()
                .gap_2()
                .px_4()
                .py_3()
                .rounded(theme::radius_menu())
                .border_1()
                .border_color(c(theme::BORDER))
                .bg(c(theme::SURFACE_SOFT))
                .child(meta(title))
                .child(long_text(reader, *seq, text, cx))
                .into_any_element()
        }
        Work::Human {
            seq,
            at,
            text,
            images,
            concierge,
            ..
        } => {
            let who = tr(if *concierge {
                "ui.thread.concierge"
            } else {
                "ui.thread.you"
            });
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap_1p5()
                .children(
                    (!text.is_empty()).then(|| my_words().child(long_text(reader, *seq, text, cx))),
                )
                .children((!images.is_empty()).then(|| stored(reader, *seq, images, SENT, cx)))
                .child(meta(format!("{who}, {}", reader.stamp(*at))))
                .into_any_element()
        }
        Work::Said { seq, text, .. } => div()
            .min_w_0()
            .child(spoken(reader.shell, format!("work-{seq}"), text, cx))
            .into_any_element(),
        Work::Drawn { seq, images, .. } => {
            stored(reader, *seq, images, DRAWN, cx).into_any_element()
        }
        Work::Tools { seq, lines } => tools(reader, *seq, lines, cx),
        Work::Background { line, .. } => {
            background_row("work", line, reader.working).into_any_element()
        }
        Work::Permission { text, allowed, .. } => div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(icon_colored(AppIcon::Permission, ICON, theme::TEXT_SUBTLE))
            .child(muted(text.clone()).min_w_0().truncate())
            .children(allowed.map(|allowed| {
                if allowed {
                    tag(tr("ui.thread.agent.allowed"), viewmodel::TagKind::Ok)
                } else {
                    tag(tr("ui.thread.agent.denied"), viewmodel::TagKind::Bad)
                }
            }))
            .into_any_element(),
        Work::Error { seq, text, .. } => div()
            .px_3()
            .py_2()
            .rounded(theme::radius())
            .bg(c(theme::DANGER_BG))
            .text_color(c(theme::DANGER))
            .child(selectable(format!("work-error-{seq}"), text.clone()))
            .into_any_element(),
    }
}

/// A message, cut when it is long.
fn long_text(reader: &Reader, seq: u64, text: &str, cx: &mut Context<Shell>) -> Div {
    let long = text.chars().count() > LONG_TEXT;
    let open = !long || reader.is_open(Fold::Text(seq));
    let body = div()
        .min_w_0()
        .child(spoken(reader.shell, format!("work-{seq}"), text, cx));
    let label = if open {
        "ui.thread.show_less"
    } else {
        "ui.thread.show_more"
    };
    div()
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .child(if open {
            body
        } else {
            body.max_h(px(160.)).overflow_hidden()
        })
        .children(long.then(|| {
            div().flex().child(
                button(
                    SharedString::from(format!("text-{seq}")),
                    tr(label),
                    BtnKind::Ghost,
                )
                .on_click(toggles(reader.tab, Fold::Text(seq), cx)),
            )
        }))
}

/// Pictures of the conversation, by their files.
fn stored(
    reader: &Reader,
    seq: u64,
    images: &[ImageRef],
    size: f32,
    cx: &mut Context<Shell>,
) -> Div {
    let source = AttachmentSource::Execution(reader.agent.execution.clone());
    let thumbs = &reader.shell.open_side().thumbs;
    let id = format!("work-image-{seq}");
    conversation::stored_images(&id, &source, images, size, thumbs, cx)
}

/// A picture of a tool; a click shows it large.
pub(super) fn picture(id: SharedString, image: Arc<Image>, cx: &mut Context<Shell>) -> AnyElement {
    let large = Arc::clone(&image);
    focusable(
        div()
            .id(id)
            .flex_none()
            .w(px(132.))
            .h(px(84.))
            .overflow_hidden()
            .rounded(theme::radius_small())
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(tr("ui.talk.picture"))
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.lightbox = Some(Arc::clone(&large));
                cx.notify();
            })),
    )
    .child(
        img(image)
            .size_full()
            .rounded(theme::radius_small())
            .object_fit(ObjectFit::Cover),
    )
    .into_any_element()
}

/// The files of the last turn, and the way to all the changes.
pub(super) fn files_card(reader: &Reader, talk: &Talk, cx: &mut Context<Shell>) -> Option<Div> {
    let (_, files) = talk.last_files()?;
    let asked = talk.turns.last().and_then(|t| t.ask.as_ref());
    let title = if matches!(asked, Some(Work::Human { .. })) {
        "ui.talk.files.title"
    } else {
        "ui.talk.files.title_order"
    };
    let (added, removed) = files
        .iter()
        .fold((0, 0), |(a, r), f| (a + f.added, r + f.removed));
    // Several repositories: nothing says which one has the file.
    let place = match reader.places().as_slice() {
        [place] => Some(place.id.clone()),
        _ => None,
    };
    let rows = files.iter().take(SHOWN_FILES).enumerate();
    Some(
        card()
            .rounded(theme::radius_menu())
            .px_2()
            .py_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .pl_2()
                    .pb_1()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(trn(title, files.len())),
                    )
                    .child(counts(added, removed, false))
                    .child(div().flex_1())
                    .child(
                        button("all-changes", tr("ui.talk.files.all"), BtnKind::Secondary)
                            .flex_none()
                            .on_click(cx.listener(|_, _, _, cx| {
                                prefs::set_column_folded(false);
                                Drawer::Git.open();
                                cx.notify();
                            })),
                    ),
            )
            .children(rows.map(|(n, file)| file_row(n, file, place.clone(), cx))),
    )
}

/// "+18 −6"; `aligned`: each in its column.
fn counts(added: u32, removed: u32, aligned: bool) -> Div {
    let number = |sign: &str, n: u32, color: theme::Color| {
        let number = div()
            .flex()
            .flex_none()
            .text_color(c(color))
            .children((n > 0).then(|| format!("{sign}{n}")));
        if aligned {
            number.w(px(40.)).justify_end()
        } else {
            number
        }
    };
    div()
        .flex()
        .flex_none()
        .gap_2()
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .child(number("+", added, theme::SUCCESS_TEXT))
        .child(number("−", removed, theme::DANGER))
}

fn file_row(
    n: usize,
    file: &WrittenFile,
    place: Option<String>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let path = file.path.replace('\\', "/");
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
    let row = div()
        .id(("written-file", n))
        .flex()
        .items_center()
        .gap(px(10.))
        .h(px(32.))
        .px_2()
        .rounded(theme::radius_tiny())
        .text_size(theme::text_secondary())
        .child(icon_colored(
            AppIcon::FileRead,
            ICON_SMALL,
            theme::TEXT_SUBTLE,
        ))
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::MEDIUM)
                .child(name.to_owned()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(folder.to_owned()),
        )
        .child(counts(file.added, file.removed, true));
    // A file out of the worktree has no page.
    let inside = !path.starts_with('/') && !path.contains(':') && !path.starts_with("~");
    let Some(place) = place.filter(|_| inside) else {
        return row;
    };
    let tab = Tab::File {
        place,
        path: path.clone(),
    };
    focusable(row)
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(SharedString::from(path))
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .on_click(cx.listener(move |this, _, _, cx| open_tab(this, tab.clone(), cx)))
}

/// Only the pictures, by moment. The moment brings back to its place in the conversation.
pub(super) fn gallery(reader: &Reader, talk: &Talk, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    let shown = talk.pictures();
    if shown.is_empty() {
        return vec![muted(tr("ui.talk.pictures.none")).into_any_element()];
    }
    let mut out = Vec::new();
    for moment in shown {
        let (tab, seq) = (reader.tab.clone(), moment.seq);
        let made: Vec<_> = moment
            .made
            .iter()
            .filter(|(_, n, _)| *n == 0)
            .flat_map(|(line, ..)| pictures_of(reader, line, cx))
            .collect();
        let who = if moment.sent.is_empty() {
            model::agent_title(&reader.shell.thread.runs, reader.agent)
        } else {
            tr("ui.thread.you").to_string()
        };
        out.push(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div().flex().child(
                        button_with_icon(
                            SharedString::from(format!("moment-{seq}")),
                            AppIcon::Back,
                            format!("{who}, {}", reader.stamp(moment.at)),
                            BtnKind::Ghost,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.thread.page_mut(&tab).go_to(Jump::Block(seq));
                            cx.notify();
                        })),
                    ),
                )
                .children(
                    (!moment.sent.is_empty()).then(|| stored(reader, seq, moment.sent, SENT, cx)),
                )
                .children(
                    (!moment.drawn.is_empty())
                        .then(|| stored(reader, seq, moment.drawn, DRAWN, cx)),
                )
                .children(
                    (!made.is_empty()).then(|| div().flex().flex_wrap().gap_2().children(made)),
                )
                .into_any_element(),
        );
    }
    out
}
