//! The remarks of the human on a document: written one by one beside the text, then sent all at
//! once to its author, who goes on from them.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::base::TextSelection;
use gpui_kit::component::input::TextareaState;
use gpui_kit::*;
use honeypot_core::{Remark, RemarkPlace, TaskId};

use super::document_answers::{not_sent, words_field, written};
use super::document_passage::{Passage, Picked, Step};
use super::document_state::{self, Paper, Sheet};
use super::{open_tab, reload};
use crate::app::Shell;
use crate::screens::cut_notice::open_is_quiet;
use crate::screens::description::spawn_on;
use honeypot_client::ServiceClient;
use honeypot_client::board::Author;
use honeypot_ui::i18n::tr;
use honeypot_view::documents::{
    Spot, again, locate, new_remark, remark_words, remarks_deleted, remarks_sent, remarks_unsent,
    send_remarks,
};
use honeypot_view::tabs::Tab;

/// How long "3 remarks sent" stays.
const SAID: Duration = Duration::from_secs(12);
/// Room above the passage a card leads to.
const ABOVE: f32 = 120.;

/// The remarks on the document of a tab.
#[derive(Default)]
pub struct Remarks {
    /// In the order of the text; first those whose passage is not in this version.
    pub(super) list: Vec<Remark>,
    /// Where each one is in the text on screen; `None`: not worked out yet.
    spots: Option<HashMap<String, Vec<Spot>>>,
    /// The one whose passage stands out.
    pub(super) active: Option<String>,
    /// The outline is asked for, in the place of the cards.
    pub(super) outline: bool,
    /// The word for the whole.
    pub(super) all: Option<Entity<TextareaState>>,
    pub(super) edit: Option<Edit>,
    pub(super) sending: bool,
    pub(super) failed: Option<String>,
    pub(super) said: Option<SaidRemarks>,
    pub(super) layout: Rc<RefCell<CardLayout>>,
}

/// A remark being changed.
pub struct Edit {
    pub(super) id: String,
    pub(super) field: Entity<TextareaState>,
    pub(super) sending: bool,
    pub(super) failed: Option<String>,
}

/// What was measured at the last draw: it places the cards at the next one.
#[derive(Default)]
pub struct CardLayout {
    pub(super) column: Pixels,
    pub(super) heights: HashMap<String, Pixels>,
}

pub struct SaidRemarks {
    pub(super) text: String,
    /// "Undo" writes these again.
    pub(super) undo: Vec<Remark>,
    /// Who got them.
    pub(super) to: Option<Author>,
    serial: u64,
}

impl Remarks {
    /// What stays when the human goes to another task: their words.
    pub(super) fn left(&mut self) -> Self {
        Self {
            all: self.all.take(),
            edit: self.edit.take(),
            ..Self::default()
        }
    }

    pub(super) fn has_words(&self, cx: &App) -> bool {
        self.all.as_ref().is_some_and(|field| written(field, cx)) || self.edit_differs(cx)
    }

    fn edit_differs(&self, cx: &App) -> bool {
        let Some(edit) = &self.edit else {
            return false;
        };
        let before = self.list.iter().find(|remark| remark.id == edit.id);
        before.is_none_or(|before| edit.field.read(cx).value().trim() != before.text)
    }

    pub(super) fn arrived(&mut self, mut list: Vec<Remark>, document: &str) {
        list.retain(|remark| remark.document == document);
        let ids = |list: &[Remark]| {
            let mut ids: Vec<String> = list.iter().map(|r| r.id.clone()).collect();
            ids.sort();
            ids
        };
        if ids(&self.list) != ids(&list) {
            self.spots = None;
        }
        // It left from another screen, or was deleted there.
        let known = |edit: &Edit| edit.sending || list.iter().any(|r| r.id == edit.id);
        if !self.edit.as_ref().is_none_or(known) {
            self.edit = None;
        }
        self.list = list;
        self.sort();
    }

    /// The text changed: the passages are looked for again.
    pub(super) fn text_changed(&mut self) {
        self.spots = None;
    }

    fn sort(&mut self) {
        let Some(spots) = &self.spots else {
            return;
        };
        let place = |remark: &Remark| {
            let spot = spots.get(&remark.id)?.first()?;
            Some((spot.0, spot.1.start))
        };
        // Those without a place come first: they need the human.
        self.list.sort_by_key(place);
    }

    /// Where the passage of a remark is; `None`: not in this version, or not known yet.
    pub(super) fn spots_of(&self, id: &str) -> Option<&[Spot]> {
        let spots = self.spots.as_ref()?.get(id)?;
        Some(spots.as_slice())
    }

    /// The text on screen was searched, and does not have the passage of this one.
    pub(super) fn is_lost(&self, id: &str) -> bool {
        (self.spots.as_ref()).is_some_and(|spots| !spots.contains_key(id))
    }

    /// Looks for the passages, once all the text can be read.
    pub(super) fn place(&mut self, sheet: &Sheet, cx: &App) {
        if self.spots.is_some() || self.list.is_empty() {
            return;
        }
        let texts: Vec<_> = (sheet.views.iter())
            .map(|view| view.read(cx).rendered_text())
            .collect();
        let ready = |(text, block): (&gpui_kit::component::text::RenderedText, &str)| {
            !text.source().is_empty() || block.trim().is_empty()
        };
        let blocks = sheet.blocks.iter().map(|block| block.text.as_str());
        if !texts.iter().zip(blocks).all(ready) {
            return;
        }
        let texts: Vec<&str> = texts.iter().map(|text| text.as_str()).collect();
        let found = |remark: &Remark| Some((remark.id.clone(), locate(&texts, &remark.places)?));
        self.spots = Some(self.list.iter().filter_map(found).collect());
        self.sort();
    }

    /// The parts of the text to mark, by block. `true`: the one that stands out.
    pub(super) fn marks(&self, marks: &mut BTreeMap<usize, Vec<(Range<usize>, bool)>>) {
        for remark in &self.list {
            let on = self.active.as_ref() == Some(&remark.id);
            for (block, range) in self.spots_of(&remark.id).into_iter().flatten() {
                marks.entry(*block).or_default().push((range.clone(), on));
            }
        }
    }
}

fn paper<'a>(shell: &'a mut Shell, tab: &Tab) -> &'a mut Paper {
    &mut shell.thread.page_mut(tab).paper
}

/// Reads those of a document, through the cache.
pub(super) fn read(shell: &mut Shell, task: &TaskId, tab: &Tab, document: &str) {
    // A service older than the remarks has none.
    if let Ok(list) = shell.store.at(task).client.remarks(task) {
        paper(shell, tab).remarks.arrived(list, document);
    }
}

/// Said before the work is approved: remarks wait on its documents.
pub fn unsent(shell: &Shell, task: &TaskId) -> Option<String> {
    let remarks = shell.store.at(task).client.remarks(task).ok()?;
    remarks_unsent(remarks.len())
}

/// The outline or the cards, at the side of the text.
pub(super) fn show_outline(shell: &mut Shell, tab: &Tab, on: bool, cx: &mut Context<Shell>) {
    paper(shell, tab).remarks.outline = on;
    cx.notify();
}

/// A card was clicked: its passage stands out and comes on screen.
pub(super) fn activate(shell: &mut Shell, tab: &Tab, id: &str, cx: &mut Context<Shell>) {
    let page = shell.thread.page_mut(tab);
    let remarks = &mut page.paper.remarks;
    remarks.active = Some(id.to_owned());
    let spot = remarks
        .spots_of(id)
        .and_then(|spots| spots.first())
        .cloned();
    if let (Some(spot), Some(sheet)) = (spot, &page.paper.sheet)
        && let Some(top) = spot_top(sheet, &spot, cx)
    {
        let area = page.scroll.bounds();
        if top < area.top() || top > area.bottom() - px(ABOVE) {
            let mut offset = page.scroll.offset();
            offset.y -= top - area.top() - px(ABOVE);
            offset.y = offset.y.clamp(-page.scroll.max_offset().y, px(0.));
            page.scroll.set_offset(offset);
        }
    }
    cx.notify();
}

/// About where a passage starts on screen, as of the last draw.
pub(super) fn spot_top(sheet: &Sheet, (block, range): &Spot, cx: &App) -> Option<Pixels> {
    let view = sheet.views.get(*block)?.read(cx);
    let (place, length) = (view.bounds(), view.rendered_text().as_str().len().max(1));
    Some(place.top() + place.size.height * (range.start as f32 / length as f32))
}

// ---------------------------------------------------------------- writing one

/// Opens the form of a remark on the passage picked.
pub(super) fn write(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let hint = tr("ui.remarks.placeholder");
    super::document_passage::open_words(shell, tab, Step::Remark, hint, window, cx);
}

/// What was picked, in the words of the text on screen.
fn places(sheet: &Sheet, picked: &Picked, cx: &App) -> Vec<RemarkPlace> {
    let place = |(block, range): &(usize, Range<usize>)| {
        let text = sheet.views.get(*block)?.read(cx).rendered_text();
        let range = text.range_for_source(range.clone())?;
        Some(RemarkPlace {
            block: *block,
            start: range.start,
            text: text.as_str().get(range)?.to_owned(),
        })
    };
    let places = picked.ranges.iter().filter_map(place);
    places
        .filter(|place| !place.text.trim().is_empty())
        .collect()
}

/// Keeps the remark being written. Nothing leaves.
pub(super) fn add(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let (Some(task), Tab::Document(name)) = (shell.thread.task.clone(), tab) else {
        return;
    };
    let Some(version) = document_state::shown(shell, tab).map(|detail| detail.shown_version) else {
        return;
    };
    let page = paper(shell, tab);
    let (Some(sheet), Some(picked), Some(words)) =
        (&page.sheet, &page.passage.picked, &page.passage.words)
    else {
        return;
    };
    if page.passage.sending {
        return;
    }
    let (picked, words) = (picked.clone(), words.clone());
    let kept = words.read(cx).value();
    let new = new_remark(version, &picked.quote, &kept, places(sheet, &picked, cx));
    let new = match new {
        Ok(new) => new,
        Err(fault) => {
            page.passage.failed = Some(fault);
            return cx.notify();
        }
    };
    page.passage.sending = true;
    page.passage.failed = None;
    cx.notify();
    let (to, name, tab) = (task.clone(), name.clone(), tab.clone());
    call(
        shell,
        &task.clone(),
        window,
        cx,
        move |client| client.add_remark(&to, &name, &new),
        move |shell, result, window, cx| {
            let result = result.map_err(|error| not_sent(shell, error));
            let Some(page) = shell.thread.page_of(&task, &tab) else {
                return;
            };
            let passage: &mut Passage = &mut page.paper.passage;
            passage.sending = false;
            match result {
                Ok(remark) => {
                    // Words typed since are the next ones: they stay, with their passage.
                    if words.read(cx).value() == kept {
                        words.update(cx, |field, cx| field.set_value("", window, cx));
                        if passage.picked.as_ref() == Some(&picked) {
                            passage.close();
                            passage.picked = None;
                        }
                    }
                    page.paper.remarks.active = Some(remark.id);
                    page.paper.remarks.outline = false;
                }
                Err(why) => passage.failed = Some(why),
            }
        },
    );
}

/// Runs `job` off the screen, then reads the page again.
fn call<T: Send + 'static>(
    shell: &Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> honeypot_client::ClientResult<T> + Send + 'static,
    done: impl FnOnce(&mut Shell, honeypot_client::ClientResult<T>, &mut Window, &mut Context<Shell>)
    + 'static,
) {
    let client = Arc::clone(&shell.store.at(task).client);
    spawn_on(client, window, cx, job, move |shell, result, window, cx| {
        done(shell, result, window, cx);
        reload(shell);
        cx.notify();
    });
}

// ---------------------------------------------------------------- changing one

pub(super) fn edit(
    shell: &mut Shell,
    tab: &Tab,
    id: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let remarks = &paper(shell, tab).remarks;
    // One at a time: the words of the other one would be lost.
    if remarks.edit_differs(cx) || remarks.edit.as_ref().is_some_and(|edit| edit.sending) {
        paper(shell, tab).remarks.failed = Some(tr("ui.remarks.fault.editing").into());
        return cx.notify();
    }
    let Some(remark) = remarks.list.iter().find(|remark| remark.id == id) else {
        return;
    };
    let text = remark.text.clone();
    let saved = tab.clone();
    let hint = tr("ui.remarks.placeholder");
    let field = words_field(hint, window, cx, move |shell, window, cx| {
        save(shell, &saved, window, cx);
    });
    field.update(cx, |field, cx| field.set_value(text, window, cx));
    TextSelection::clear(window, cx);
    field.read(cx).focus_handle(cx).focus(window, cx);
    let remarks = &mut paper(shell, tab).remarks;
    remarks.failed = None;
    remarks.active = Some(id.to_owned());
    remarks.edit = Some(Edit {
        id: id.to_owned(),
        field,
        sending: false,
        failed: None,
    });
    cx.notify();
}

pub(super) fn leave_edit(shell: &mut Shell, tab: &Tab, cx: &mut Context<Shell>) {
    let remarks = &mut paper(shell, tab).remarks;
    remarks.edit = None;
    remarks.failed = None;
    cx.notify();
}

pub(super) fn save(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let cut = open_is_quiet(shell);
    let Some(edit) = paper(shell, tab).remarks.edit.as_mut() else {
        return;
    };
    if cut || edit.sending {
        return;
    }
    let text = match remark_words(&edit.field.read(cx).value()) {
        Ok(text) => text,
        Err(fault) => {
            edit.failed = Some(fault);
            return cx.notify();
        }
    };
    edit.sending = true;
    edit.failed = None;
    cx.notify();
    let (id, to, tab) = (edit.id.clone(), task.clone(), tab.clone());
    call(
        shell,
        &task.clone(),
        window,
        cx,
        move |client| client.edit_remark(&to, &id, &text),
        move |shell, result, _, _| {
            let failed = result.err().map(|error| not_sent(shell, error));
            let Some(page) = shell.thread.page_of(&task, &tab) else {
                return;
            };
            let remarks = &mut page.paper.remarks;
            match (failed, remarks.edit.as_mut()) {
                (Some(why), Some(edit)) => {
                    edit.sending = false;
                    edit.failed = Some(why);
                }
                (None, _) => {
                    remarks.edit = None;
                    remarks.failed = None;
                }
                (Some(_), None) => {}
            }
        },
    );
}

/// Deletes these, with an "Undo".
pub(super) fn delete(
    shell: &mut Shell,
    tab: &Tab,
    ids: Vec<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let remarks = &mut paper(shell, tab).remarks;
    if remarks.sending {
        return;
    }
    let mut gone = remarks.list.clone();
    gone.retain(|remark| ids.contains(&remark.id));
    if gone.is_empty() {
        return;
    }
    if (remarks.edit.as_ref()).is_some_and(|edit| ids.contains(&edit.id)) {
        remarks.edit = None;
    }
    remarks.sending = true;
    remarks.failed = None;
    cx.notify();
    let (to, tab) = (task.clone(), tab.clone());
    call(
        shell,
        &task.clone(),
        window,
        cx,
        move |client| {
            let mut deleted = Vec::new();
            for remark in gone {
                match client.delete_remark(&to, &remark.id) {
                    Ok(()) => deleted.push(remark),
                    Err(error) => return Ok((deleted, Some(error))),
                }
            }
            Ok((deleted, None))
        },
        move |shell, result, window, cx| {
            let (deleted, error) = match result {
                Ok(done) => done,
                Err(error) => (Vec::new(), Some(error)),
            };
            let failed = error.map(|error| not_sent(shell, error));
            let Some(page) = shell.thread.page_of(&task, &tab) else {
                return;
            };
            page.paper.remarks.sending = false;
            page.paper.remarks.failed = failed;
            if !deleted.is_empty() {
                let text = remarks_deleted(deleted.len());
                say(shell, &task, &tab, text, deleted, None, window, cx);
            }
        },
    );
}

/// Writes the deleted ones again: the service gives them other ids.
pub(super) fn undo(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let remarks = &mut paper(shell, tab).remarks;
    let Some(said) = remarks.said.take() else {
        return;
    };
    cx.notify();
    let (to, tab) = (task.clone(), tab.clone());
    call(
        shell,
        &task.clone(),
        window,
        cx,
        move |client| {
            let mut left = said.undo;
            while let Some(remark) = left.first() {
                if let Err(error) = client.add_remark(&to, &remark.document, &again(remark)) {
                    return Ok((left, Some(error)));
                }
                left.remove(0);
            }
            Ok((left, None))
        },
        move |shell, result, window, cx| {
            let Ok((left, Some(error))) = result else {
                return;
            };
            // Those that did not come back can be asked for again.
            let why = not_sent(shell, error);
            say(shell, &task, &tab, why, left, None, window, cx);
        },
    );
}

// ---------------------------------------------------------------- sending them

/// The field of the bar, made the first time it is shown.
pub(super) fn settle(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let remarks = &paper(shell, tab).remarks;
    if remarks.list.is_empty() || remarks.all.is_some() {
        return;
    }
    let sent = tab.clone();
    let field = words_field(
        tr("ui.remarks.all"),
        window,
        cx,
        move |shell, window, cx| send(shell, &sent, window, cx),
    );
    field.update(cx, |field, cx| field.set_auto_grow(1, 5, cx));
    paper(shell, tab).remarks.all = Some(field);
}

pub(super) fn send(shell: &mut Shell, tab: &Tab, window: &mut Window, cx: &mut Context<Shell>) {
    let (Some(task), Tab::Document(name)) = (shell.thread.task.clone(), tab) else {
        return;
    };
    if open_is_quiet(shell) {
        return;
    }
    let remarks = &mut paper(shell, tab).remarks;
    if remarks.sending || remarks.list.is_empty() {
        return;
    }
    let field = remarks.all.clone();
    let word = field.as_ref().map(|field| field.read(cx).value());
    let word = word.unwrap_or_default();
    let ids: Vec<String> = remarks.list.iter().map(|r| r.id.clone()).collect();
    let count = ids.len();
    let asked = match remarks.edit_differs(cx) {
        true => Err(tr("ui.remarks.fault.editing").into()),
        false => send_remarks(ids, &word),
    };
    let asked = match asked {
        Ok(asked) => asked,
        Err(fault) => {
            remarks.failed = Some(fault);
            return cx.notify();
        }
    };
    remarks.edit = None;
    remarks.sending = true;
    remarks.failed = None;
    cx.notify();
    let (to, name, tab) = (task.clone(), name.clone(), tab.clone());
    call(
        shell,
        &task.clone(),
        window,
        cx,
        move |client| client.send_remarks(&to, &name, &asked),
        move |shell, result, window, cx| {
            let result = result.map_err(|error| not_sent(shell, error));
            let Some(page) = shell.thread.page_of(&task, &tab) else {
                return;
            };
            let remarks = &mut page.paper.remarks;
            remarks.sending = false;
            match result {
                Ok(sent) => {
                    // Words typed since are for the next time.
                    if let Some(field) = field.filter(|field| field.read(cx).value() == word) {
                        field.update(cx, |field, cx| field.set_value("", window, cx));
                    }
                    let text = remarks_sent(count, &sent.to);
                    let to = Some(sent.to);
                    say(shell, &task, &tab, text, Vec::new(), to, window, cx);
                }
                Err(why) => remarks.failed = Some(why),
            }
        },
    );
}

/// The conversation of the agent that got them.
pub(super) fn see(shell: &mut Shell, tab: &Tab, cx: &mut Context<Shell>) {
    let said = paper(shell, tab).remarks.said.take();
    let to = said.and_then(|said| said.to);
    let agent = to.and_then(|to| to.actor.agent().cloned());
    open_tab(shell, agent.map_or(Tab::Home, Tab::Agent), cx);
}

/// The next number of a [`SaidRemarks`]: never the same twice, whatever page it is on.
static SERIAL: AtomicU64 = AtomicU64::new(1);

#[expect(clippy::too_many_arguments)]
fn say(
    shell: &mut Shell,
    task: &TaskId,
    tab: &Tab,
    text: String,
    undo: Vec<Remark>,
    to: Option<Author>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(page) = shell.thread.page_of(task, tab) else {
        return;
    };
    let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
    page.paper.said = None;
    page.paper.remarks.said = Some(SaidRemarks {
        text,
        undo,
        to,
        serial,
    });
    let (task, tab) = (task.clone(), tab.clone());
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(SAID).await;
        let _ = this.update(cx, |shell, cx| {
            let page = shell.thread.page_of(&task, &tab);
            let said = page.map(|page| &mut page.paper.remarks.said);
            if let Some(said) = said
                && said.as_ref().is_some_and(|said| said.serial == serial)
            {
                *said = None;
                cx.notify();
            }
        });
    })
    .detach();
}
