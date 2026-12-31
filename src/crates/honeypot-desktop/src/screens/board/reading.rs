//! Reading a version does not open the task or advance any visit mark.
use super::{Drawn, meta, preview_body};
use crate::{app::Shell, screens::thread};
use gpui_kit::*;
use honeypot_core::TaskId;
use honeypot_core::pictures::{kept_file, picture_links};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::markdown::markdown;
use honeypot_ui::markdown_pictures::DocumentPictures;
use honeypot_ui::theme;
use honeypot_view::board::{Preview, synthesis::Block};
use std::sync::Arc;

type Cached = (TaskId, Block, Option<Result<SharedString, ()>>);

#[derive(Default)]
pub(super) struct Reading {
    hover: Option<Task<()>>,
    open: Vec<(TaskId, Block, ScrollHandle, Point<Pixels>)>,
    cache: Vec<Cached>,
    links: std::cell::RefCell<std::collections::HashMap<(TaskId, String), FocusHandle>>,
}

// Sections and editorial labels share the same immutable document body.
fn same_body(a: &Block, b: &Block) -> bool {
    a.document == b.document && a.version == b.version
}

impl Reading {
    // Keep the keyboard on the same source while its link becomes the Back button.
    fn link(&self, id: &TaskId, block: &Block, cx: &mut App) -> FocusHandle {
        self.links
            .borrow_mut()
            .entry((id.clone(), block.id.clone()))
            .or_insert_with(|| cx.focus_handle().tab_index(0).tab_stop(true))
            .clone()
    }

    pub fn active(&self, id: &TaskId) -> bool {
        self.open.iter().any(|(t, ..)| t == id)
    }
    pub fn retain(&mut self, floating: Option<&TaskId>, pinned: Option<&TaskId>) {
        self.links
            .get_mut()
            .retain(|(task, _), _| Some(task) == floating || Some(task) == pinned);
        self.open
            .retain(|(task, ..)| Some(task) == floating || Some(task) == pinned);
    }
    pub fn back(&mut self, id: &TaskId) -> bool {
        let Some(i) = self.open.iter().position(|(task, ..)| task == id) else {
            return false;
        };
        let (_, _, scroll, offset) = self.open.remove(i);
        scroll.set_offset(offset);
        true
    }
}

fn read(shell: &mut Shell, task: TaskId, source: Block, cx: &mut Context<Shell>) {
    let name = source.document.clone();
    let state = &mut shell.board.preview;
    state.reading.hover = None;
    let scroll = if state.pinned() == Some(&task) {
        &state.pinned_scroll
    } else {
        &state.scroll
    }
    .clone();
    let reading = &mut state.reading;
    if let Some((_, block, ..)) = reading.open.iter_mut().find(|(t, ..)| *t == task) {
        *block = source.clone();
    } else {
        reading.open.push((
            task.clone(),
            source.clone(),
            scroll.clone(),
            scroll.offset(),
        ));
    }
    scroll.set_offset(Point::default());
    cx.notify();
    if source.version.is_some()
        && reading
            .cache
            .iter()
            .any(|(t, s, v)| *t == task && same_body(s, &source) && !matches!(v, Some(Err(_))))
    {
        return;
    }
    reading
        .cache
        .retain(|(t, s, _)| *t != task || !same_body(s, &source));
    if reading.cache.len() >= 12 {
        reading.cache.remove(0);
    }
    reading.cache.push((task.clone(), source.clone(), None));
    let client = Arc::clone(&shell.store.at(&task).client);
    let id = task.clone();
    let version = source.version;
    let load = cx.background_executor().spawn(async move {
        match version {
            Some(v) => client.document_at(&id, &name, v),
            None => client.document(&id, &name),
        }
        .ok()
        .filter(|d| version.is_none_or(|v| d.shown_version == v))
        .map(|d| SharedString::from(d.text))
        .ok_or(())
    });
    cx.spawn(async move |this, cx| {
        let result = load.await;
        let _ = this.update(cx, |shell, cx| {
            let cache = &mut shell.board.preview.reading.cache;
            if let Some((_, _, value)) = cache
                .iter_mut()
                .find(|(t, s, _)| *t == task && same_body(s, &source))
            {
                *value = Some(result);
                cx.notify();
            }
        });
    })
    .detach();
}

pub(super) fn contents(
    drawn: &Drawn,
    id: &TaskId,
    preview: &Preview,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let reading = &drawn.shell.board.preview.reading;
    let mut parts = Vec::new();
    if let Some((_, source, ..)) = reading.open.iter().find(|(t, ..)| t == id) {
        let task = id.clone();
        parts.push(
            button(
                "source-back",
                tr("ui.board.back_summary"),
                BtnKind::Secondary,
            )
            .track_focus(&reading.link(id, source, cx))
            .on_click(cx.listener(move |shell, _, _, cx| {
                shell.board.preview.reading.back(&task);
                cx.notify();
            }))
            .into_any_element(),
        );
        let latest = preview.sources.iter().find(|s| s.id == source.id);
        if let Some(new) = latest.filter(|s| *s != source) {
            let task = id.clone();
            let new = new.clone();
            parts.push(
                button(
                    "source-refresh",
                    tr("ui.board.refresh_summary"),
                    BtnKind::Primary,
                )
                .on_click(
                    cx.listener(move |shell, _, _, cx| read(shell, task.clone(), new.clone(), cx)),
                )
                .into_any_element(),
            );
        }
        let cached = reading
            .cache
            .iter()
            .find(|(t, s, _)| t == id && same_body(s, source));
        let value = cached.and_then(|(_, _, v)| v.as_ref());
        if latest.is_some() {
            let name = source.document.clone();
            let task = id.clone();
            let version = source.version.filter(|_| matches!(value, Some(Ok(_))));
            parts.push(
                button("source-open", tr("ui.board.open_source"), BtnKind::Ghost)
                    .on_click(cx.listener(move |shell, _, window, cx| {
                        shell.open_task(&task, window, cx);
                        if let Some(v) = version {
                            thread::open_source(shell, &name, v, cx)
                        } else {
                            thread::open_tab(
                                shell,
                                honeypot_view::tabs::Tab::Document(name.clone()),
                                cx,
                            )
                        }
                    }))
                    .into_any_element(),
            );
        }
        // Whole under the head of the one that floats, which is lower.
        let floats = drawn.shell.board.preview.pinned() != Some(id);
        let tallest = if floats { 220. } else { 320. };
        let actions = div()
            .flex()
            .flex_wrap()
            .gap_1()
            .items_center()
            .children(parts);
        let mut parts = vec![actions.into_any_element()];
        if let Some(version) = source.version {
            parts.push(meta(format!("{} · v{version}", source.title)).into_any_element());
        }
        // Those kept with the documents show here too.
        let elsewhere = |text: &str| {
            let links = picture_links(text);
            links
                .iter()
                .any(|link| kept_file(link.address(text)).is_none())
        };
        if matches!(value, Some(Ok(text)) if elsewhere(text)) {
            parts.push(meta(tr("ui.board.source_images")).into_any_element());
        }
        let body = match value {
            Some(Ok(text)) => {
                let shown = match &source.item {
                    None => text.clone(),
                    Some(item) => match honeypot_core::sections::item_section(text, item) {
                        Some(part) => SharedString::from(part.to_owned()),
                        None => {
                            parts.push(meta(tr("ui.board.missing_source")).into_any_element());
                            text.clone()
                        }
                    },
                };
                let pictures = DocumentPictures::new(&drawn.shell.store.at(id).thumbs, id);
                let text = markdown(
                    format!("read-{id}-{}-{:?}", source.id, source.version),
                    shown,
                );
                pictures
                    .dress(text)
                    .image_source(move |uri: &SharedUri| {
                        let kept = pictures.image_source(uri);
                        kept.unwrap_or_else(|| ImageSource::from(uri.clone()))
                    })
                    .selectable(true)
                    .text_size(theme::text_body())
                    .into_any_element()
            }
            None if cached.is_some() => spinner("loading-source").into_any_element(),
            _ => meta(tr("ui.board.missing_source")).into_any_element(),
        };
        parts.push(
            div()
                .id(format!("body-{id}-{}-{:?}", source.id, source.version))
                .max_h(px(tallest))
                .overflow_y_scroll()
                .child(body)
                .into_any_element(),
        );
        return parts;
    }
    for source in &preview.sources {
        let task = id.clone();
        let block = source.clone();
        let hovered = block.clone();
        let over = task.clone();
        let mut title = source.title.clone();
        if let Some(v) = source.version {
            title.push_str(&format!(" · v{v}"));
        }
        if let Some(item) = &source.item {
            title.push_str(&format!(" · {item}"));
        }
        if source.previous {
            title = format!("{} · {title}", tr("ui.board.variant"));
        }
        parts.push(
            div()
                .id(format!("source-{id}-{}", source.id))
                .role(Role::Button)
                .aria_label(title.clone())
                .track_focus(&reading.link(id, source, cx))
                .focus_visible(theme::focus_ring)
                .cursor_pointer()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .underline()
                .child(title)
                .on_hover(cx.listener(move |shell, on: &bool, _, cx| {
                    let id = over.clone();
                    let block = hovered.clone();
                    shell.board.preview.reading.hover = on.then(|| {
                        cx.spawn(async move |this, cx| {
                            cx.background_executor()
                                .timer(std::time::Duration::from_millis(550))
                                .await;
                            let _ = this.update(cx, |shell, cx| {
                                let state = &shell.board.preview;
                                if state.floating() == Some(&id) || state.pinned() == Some(&id) {
                                    read(shell, id, block, cx);
                                }
                            });
                        })
                    });
                }))
                .on_click(
                    cx.listener(move |shell, _, _, cx| {
                        read(shell, task.clone(), block.clone(), cx)
                    }),
                )
                .into_any_element(),
        );
        if !source.markdown.is_empty()
            && !preview.say.text.contains(&source.markdown)
            && !preview
                .quote
                .as_ref()
                .is_some_and(|q| q.text.contains(&source.markdown))
        {
            parts.push(
                markdown(
                    format!("abstract-{id}-{}", source.id),
                    source.markdown.clone(),
                )
                .text_size(theme::text_secondary())
                .into_any_element(),
            );
        }
    }
    parts.extend(preview_body::parts(preview, drawn.cut_for(id).is_some()));
    parts
}
