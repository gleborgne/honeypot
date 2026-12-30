//! The other side of the small window: the note becomes a new task. The task is made as the "New
//! task" dialog makes it, with its pictures; no agent starts.

use std::sync::Arc;

use gpui_kit::*;
use jiff::Timestamp;

use super::{Done, NoteWindow, row, subtle_icon, target_button, trouble_line};
use crate::screens::close_task::project_of;
use crate::screens::new_task;
use crate::screens::points::pick;
use crate::store::Side;
use honeypot_client::board::NewTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::points::NoteForm;
use honeypot_view::quick_note::{
    self, ChoiceWords, Destination, Mode, ProjectRow, Shelf, Spot, destination, proposed,
    spot_to_keep,
};
use honeypot_view::task_title::title_of;

impl NoteWindow {
    /// The projects of this computer, then those of the other machines.
    pub(super) fn shelves(&self) -> Vec<Shelf> {
        let projects = |side: &Side| {
            let all = side.projects.iter();
            all.map(|p| (p.id.clone(), side.project_name(&p.id)))
                .collect::<Vec<_>>()
        };
        let now = Timestamp::now();
        let here = Shelf {
            projects: projects(self.store.side(None)),
            ..Shelf::default()
        };
        let away = self.store.away.iter().map(|away| Shelf {
            machine: Some(away.id().clone()),
            name: away.name().to_owned(),
            trouble: quick_note::shelf_trouble(&away.view, now),
            projects: projects(&away.side),
        });
        [here].into_iter().chain(away).collect()
    }

    /// Where the new task would go.
    fn spot_now(&self, shelves: &[Shelf]) -> Spot {
        let shown = self.card().map(|card| Spot {
            machine: self.store.place(&card.id).map(|away| away.id().clone()),
            project: Some(project_of(card)),
        });
        proposed(self.spot.as_ref(), shown, shelves)
    }

    /// The project kept with the words.
    pub(super) fn spot_to_keep(&self) -> Option<Spot> {
        if self.mode == Mode::Point {
            return self.spot.clone();
        }
        let shelves = self.shelves();
        let known = self.task.is_none() || self.card().is_some();
        spot_to_keep(
            self.spot.as_ref(),
            &self.spot_now(&shelves),
            &shelves,
            known,
        )
    }

    /// Opens the list of the projects, its arrows on the current one.
    pub(super) fn pick_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let shelves = self.shelves();
        let spot = self.spot_now(&shelves);
        let rows = quick_note::project_rows(&shelves, "");
        let on = rows
            .iter()
            .filter_map(ProjectRow::spot)
            .position(|row| row == spot);
        let search = quick_note::words().search.into();
        self.pick = Some(pick::searching(search, on.unwrap_or(0), window, cx));
        cx.notify();
    }

    fn project_field(
        &self,
        words: &ChoiceWords,
        to: &Destination,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mark = if to.project || to.gone {
            AppIcon::Folder
        } else {
            AppIcon::NoProject
        };
        let label = if to.pickable {
            format!("{} : {}", words.change_project, to.name)
        } else {
            to.name.clone()
        };
        let button = target_button("note-project", label)
            .child(subtle_icon(mark))
            .children(to.project.then(|| row::meta(words.into.clone())))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    // A long name is cut, never the machine.
                    .child(div().min_w_0().truncate().child(to.name.clone()))
                    .children(
                        (to.machine.clone())
                            .map(|machine| div().flex_none().child(format!("· {machine}"))),
                    ),
            );
        if !to.pickable {
            return button;
        }
        let button = button.child(icon(AppIcon::UnfoldAll, ICON_SMALL));
        let button = with_tooltip(button, SharedString::from(words.change_project.clone()));
        self.pressable(button)
            .on_click(cx.listener(|this, _, window, cx| {
                this.pick_project(window, cx);
            }))
    }

    pub(super) fn task_body(
        &self,
        words: &ChoiceWords,
        form: &NoteForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let shelves = self.shelves();
        let to = destination(&self.spot_now(&shelves), &shelves);
        let create = button("note-create", words.create.clone(), BtnKind::Primary);
        let create = if self.busy || to.trouble.is_some() || self.field.is_empty(cx) {
            disabled_primary(create)
        } else {
            create.on_click(cx.listener(|this, _, window, cx| this.save(window, cx)))
        };
        let mark = match to.gone {
            true => AppIcon::CircleAlert,
            false => AppIcon::Unplug,
        };
        let trouble = to.trouble.clone().map(|line| trouble_line(mark, line));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(self.project_field(words, &to, cx))
            .children(self.words(&words.placeholder, window, cx))
            .children(trouble)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(row::meta(form.save_key.clone()))
                    .child(create),
            )
            .child(row::meta(words.foot.clone()).flex_initial())
    }

    pub(super) fn create_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shelves = self.shelves();
        let spot = self.spot_now(&shelves);
        let to = destination(&spot, &shelves);
        if to.trouble.is_some() {
            return;
        }
        let (text, files) = self.field.written(cx).of_task();
        let title = title_of(&text);
        if title.is_empty() {
            self.field.error = Some(tr("ui.new.need_text"));
            cx.notify();
            return;
        }
        let new = NewTask {
            title: title.clone(),
            description: text,
            links: spot.links(),
            ticket_url: None,
        };
        let machine = spot.machine;
        let project = spot.project;
        let client = Arc::clone(&self.store.side(machine.as_ref()).client);
        self.busy = true;
        self.field.leaves();
        let running = cx
            .background_executor()
            .spawn(async move { new_task::create(client.as_ref(), new, project, files, None) });
        cx.spawn_in(window, async move |this, cx| {
            let result = running.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(outcome) => {
                        let missing = !outcome.failed.is_empty();
                        this.done = Some(Done::Task(quick_note::created(&to, &title, missing)));
                        if !missing {
                            Self::close_soon(window, cx);
                        }
                    }
                    // Nothing exists: what was written stays, with why.
                    Err(error) => {
                        let problem = this.store.refusal(error, machine.as_ref());
                        let why = problem.map(|problem| problem.text.into());
                        this.field.comes_back(why, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
